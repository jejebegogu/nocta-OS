#![allow(non_snake_case)]
#![allow(clippy::too_many_arguments)]
//! Funktionen, die Nocta ausdrücklich nicht unterstützt (KI-PE-073).
//!
//! Chromium lädt viele DLLs verzögert und bricht ab, wenn eine Funktion darin ganz fehlt. Meldet
//! sie dagegen einen Fehler, verzichtet es auf die Sache. Jede Funktion hier tut nichts und sagt
//! das auch: ERROR_NOT_SUPPORTED, E_NOTIMPL oder der Fehlercode, den die Dokumentation der
//! jeweiligen Schnittstelle dafür vorsieht.
//!
//! Quellen: Microsoft-Dokumentation der einzelnen Funktionen; Argumente nach Microsofts
//! Metadaten (Crate `windows-sys`).

use crate::teb;

const NOT_SUPPORTED: u32 = 50;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const STATUS_NOT_SUPPORTED: i32 = 0xC000_00BB_u32 as i32;
/// „Diese Funktion gibt es noch nicht“
const JET_WRN_NYI: i32 = -1;
const NTE_NOT_SUPPORTED: i32 = 0x8009_0029_u32 as i32;
const TBS_E_TPM_NOT_FOUND: u32 = 0x8028_400F;
const DMLERR_SYS_ERROR: u32 = 0x400F;
const HIDP_STATUS_NOT_IMPLEMENTED: i32 = 0xC011_0020_u32 as i32;

/// FALSE oder NULL mit ERROR_NOT_SUPPORTED
fn no() -> i32 {
    teb::set_last_error(NOT_SUPPORTED);
    0
}

// ---- advapi32: Eingeschränkte Token, fremde Anmeldungen, CryptoAPI-Signaturen -------------------

extern "win64" fn AccessCheck(_a0: usize, _a1: usize, _a2: u32, _a3: usize, _a4: usize, _a5: usize, _a6: usize, _a7: usize) -> i32 {
    no()
}
extern "win64" fn AddConditionalAce(_a0: usize, _a1: u32, _a2: u32, _a3: u8, _a4: u32, _a5: usize, _a6: usize, _a7: usize) -> i32 {
    no()
}
extern "win64" fn AddMandatoryAce(_a0: usize, _a1: u32, _a2: u32, _a3: u32, _a4: usize) -> i32 {
    no()
}
extern "win64" fn CreateProcessAsUserW(
    _a0: usize,
    _a1: usize,
    _a2: usize,
    _a3: usize,
    _a4: usize,
    _a5: i32,
    _a6: u32,
    _a7: usize,
    _a8: usize,
    _a9: usize,
    _a10: usize,
) -> i32 {
    no()
}
extern "win64" fn CreateProcessWithTokenW(
    _a0: usize,
    _a1: u32,
    _a2: usize,
    _a3: usize,
    _a4: u32,
    _a5: usize,
    _a6: usize,
    _a7: usize,
    _a8: usize,
) -> i32 {
    no()
}
extern "win64" fn CreateRestrictedToken(
    _a0: usize,
    _a1: u32,
    _a2: u32,
    _a3: usize,
    _a4: u32,
    _a5: usize,
    _a6: u32,
    _a7: usize,
    _a8: usize,
) -> i32 {
    no()
}
extern "win64" fn CryptGetProvParam(_a0: usize, _a1: u32, _a2: usize, _a3: usize, _a4: u32) -> i32 {
    no()
}
extern "win64" fn CryptSetHashParam(_a0: usize, _a1: u32, _a2: usize, _a3: u32) -> i32 {
    no()
}
extern "win64" fn CryptSignHashW(_a0: usize, _a1: u32, _a2: usize, _a3: u32, _a4: usize, _a5: usize) -> i32 {
    no()
}
extern "win64" fn LogonUserW(_a0: usize, _a1: usize, _a2: usize, _a3: u32, _a4: u32, _a5: usize) -> i32 {
    no()
}
extern "win64" fn LsaAddAccountRights(_a0: usize, _a1: usize, _a2: usize, _a3: u32) -> i32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn LsaClose(_a0: usize) -> i32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn LsaOpenPolicy(_a0: usize, _a1: usize, _a2: u32, _a3: usize) -> i32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn SetThreadToken(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn SetTokenInformation(_a0: usize, _a1: i32, _a2: usize, _a3: u32) -> i32 {
    no()
}
extern "win64" fn ImpersonateNamedPipeClient(_a0: usize) -> i32 {
    no()
}
extern "win64" fn CreateProcessWithLogonW(
    _a0: usize,
    _a1: usize,
    _a2: usize,
    _a3: u32,
    _a4: usize,
    _a5: usize,
    _a6: u32,
    _a7: usize,
    _a8: usize,
    _a9: usize,
    _a10: usize,
) -> i32 {
    no()
}
extern "win64" fn CryptDecrypt(_a0: usize, _a1: usize, _a2: i32, _a3: u32, _a4: usize, _a5: usize) -> i32 {
    no()
}
extern "win64" fn CryptDestroyKey(_a0: usize) -> i32 {
    no()
}
extern "win64" fn CryptEnumProvidersW(_a0: u32, _a1: usize, _a2: u32, _a3: usize, _a4: usize, _a5: usize) -> i32 {
    no()
}
extern "win64" fn CryptExportKey(_a0: usize, _a1: usize, _a2: u32, _a3: u32, _a4: usize, _a5: usize) -> i32 {
    no()
}
extern "win64" fn CryptGetUserKey(_a0: usize, _a1: u32, _a2: usize) -> i32 {
    no()
}
extern "win64" fn OpenTraceW(_a0: usize) -> u64 {
    no();
    u64::MAX // INVALID_PROCESSTRACE_HANDLE
}
extern "win64" fn SetEntriesInAclA(_a0: u32, _a1: usize, _a2: usize, _a3: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn DeriveCapabilitySidsFromName(_a0: usize, _a1: usize, _a2: usize, _a3: usize, _a4: usize) -> i32 {
    no()
}

// ---- bthprops: Bluetooth ------------------------------------------------------------------------

extern "win64" fn BluetoothEnableDiscovery(_a0: usize, _a1: i32) -> i32 {
    no()
}
extern "win64" fn BluetoothEnableIncomingConnections(_a0: usize, _a1: i32) -> i32 {
    no()
}
extern "win64" fn BluetoothGetRadioInfo(_a0: usize, _a1: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn BluetoothIsConnectable(_a0: usize) -> i32 {
    no()
}
extern "win64" fn BluetoothSdpGetAttributeValue(_a0: usize, _a1: u32, _a2: u16, _a3: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn BluetoothSdpGetContainerElementData(_a0: usize, _a1: u32, _a2: usize, _a3: usize) -> u32 {
    NOT_SUPPORTED
}

// ---- cfgmgr32: Meldungen über angesteckte Geräte ------------------------------------------------

extern "win64" fn CM_Register_Notification(_a0: usize, _a1: usize, _a2: usize, _a3: usize) -> u32 {
    0x20 // CR_CALL_NOT_IMPLEMENTED
}
extern "win64" fn CM_Unregister_Notification(_a0: usize) -> u32 {
    0x20 // CR_CALL_NOT_IMPLEMENTED
}

// ---- comctl32: Aufgabendialoge ------------------------------------------------------------------

extern "win64" fn TaskDialogIndirect(_a0: usize, _a1: usize, _a2: usize, _a3: usize) -> i32 {
    E_NOTIMPL
}

// ---- comdlg32: Druckdialog ----------------------------------------------------------------------

extern "win64" fn PrintDlgExW(_a0: usize) -> i32 {
    E_NOTIMPL
}

// ---- crypt32: ASN.1-Strukturen und PFX-Dateien --------------------------------------------------

extern "win64" fn CryptDecodeObjectEx(_a0: u32, _a1: usize, _a2: usize, _a3: u32, _a4: u32, _a5: usize, _a6: usize, _a7: usize) -> i32 {
    no()
}
extern "win64" fn CryptEncodeObjectEx(_a0: u32, _a1: usize, _a2: usize, _a3: u32, _a4: usize, _a5: usize, _a6: usize) -> i32 {
    no()
}
extern "win64" fn PFXImportCertStore(_a0: usize, _a1: usize, _a2: u32) -> usize {
    no() as usize
}

// ---- cryptui: Zertifikatsdialoge ----------------------------------------------------------------

extern "win64" fn CryptUIDlgCertMgr(_a0: usize) -> i32 {
    no()
}
extern "win64" fn CryptUIDlgViewCertificateW(_a0: usize, _a1: usize) -> i32 {
    no()
}

// ---- dbghelp: Speicherabbilder und Symboldateien ------------------------------------------------

extern "win64" fn MiniDumpWriteDump(_a0: usize, _a1: u32, _a2: usize, _a3: i32, _a4: usize, _a5: usize, _a6: usize) -> i32 {
    no()
}
extern "win64" fn SymGetModuleInfo64(_a0: usize, _a1: u64, _a2: usize) -> i32 {
    no()
}
extern "win64" fn SymGetSearchPathW(_a0: usize, _a1: usize, _a2: u32) -> i32 {
    no()
}
extern "win64" fn SymSetSearchPathW(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn SymSrvGetFileIndexInfo(_a0: usize, _a1: usize, _a2: u32) -> i32 {
    no()
}
extern "win64" fn UnDecorateSymbolName(_a0: usize, _a1: usize, _a2: u32, _a3: u32) -> u32 {
    no() as u32
}
extern "win64" fn StackWalk64(
    _a0: u32,
    _a1: usize,
    _a2: usize,
    _a3: usize,
    _a4: usize,
    _a5: usize,
    _a6: usize,
    _a7: usize,
    _a8: usize,
) -> i32 {
    no()
}
extern "win64" fn SymFunctionTableAccess64(_a0: usize, _a1: u64) -> usize {
    no() as usize
}

// ---- dcomp: DirectComposition -------------------------------------------------------------------

extern "win64" fn DCompositionCreateDevice(_a0: usize, _a1: usize, _a2: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn DCompositionCreateSurfaceHandle(_a0: u32, _a1: usize, _a2: usize) -> i32 {
    E_NOTIMPL
}

// ---- esent: ESE-Datenbanken (Verlauf des alten Edge) --------------------------------------------

extern "win64" fn JetAttachDatabase2W(_a0: usize, _a1: usize, _a2: u32, _a3: u32) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetBeginSessionW(_a0: usize, _a1: usize, _a2: usize, _a3: usize) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetCloseTable(_a0: usize, _a1: usize) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetCreateInstanceW(_a0: usize, _a1: usize) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetGetTableColumnInfoW(_a0: usize, _a1: usize, _a2: usize, _a3: usize, _a4: u32, _a5: u32) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetInit(_a0: usize) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetMove(_a0: usize, _a1: usize, _a2: i32, _a3: u32) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetOpenDatabaseW(_a0: usize, _a1: usize, _a2: usize, _a3: usize, _a4: u32) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetOpenTableW(_a0: usize, _a1: u32, _a2: usize, _a3: usize, _a4: u32, _a5: u32, _a6: usize) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetRetrieveColumn(_a0: usize, _a1: usize, _a2: u32, _a3: usize, _a4: u32, _a5: usize, _a6: u32, _a7: usize) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetSetSystemParameterW(_a0: usize, _a1: usize, _a2: u32, _a3: usize, _a4: usize) -> i32 {
    JET_WRN_NYI
}
extern "win64" fn JetTerm(_a0: usize) -> i32 {
    JET_WRN_NYI
}

// ---- fwpuclnt: Windows-Firewall -----------------------------------------------------------------

extern "win64" fn FwpmEngineClose0(_a0: usize) -> i32 {
    NOT_SUPPORTED as i32
}
extern "win64" fn FwpmEngineOpen0(_a0: usize, _a1: u32, _a2: usize, _a3: usize, _a4: usize) -> i32 {
    NOT_SUPPORTED as i32
}
extern "win64" fn FwpmFilterDeleteByKey0(_a0: usize, _a1: usize) -> i32 {
    NOT_SUPPORTED as i32
}
extern "win64" fn FwpmProviderDeleteByKey0(_a0: usize, _a1: usize) -> i32 {
    NOT_SUPPORTED as i32
}
extern "win64" fn FwpmSubLayerDeleteByKey0(_a0: usize, _a1: usize) -> i32 {
    NOT_SUPPORTED as i32
}
extern "win64" fn FwpmTransactionAbort0(_a0: usize) -> i32 {
    NOT_SUPPORTED as i32
}
extern "win64" fn FwpmTransactionBegin0(_a0: usize, _a1: u32) -> i32 {
    NOT_SUPPORTED as i32
}
extern "win64" fn FwpmTransactionCommit0(_a0: usize) -> i32 {
    NOT_SUPPORTED as i32
}

// ---- gdi32: Pfade und Metadateien ---------------------------------------------------------------

extern "win64" fn BeginPath(_a0: usize) -> i32 {
    no()
}
extern "win64" fn CancelDC(_a0: usize) -> i32 {
    no()
}
extern "win64" fn CloseEnhMetaFile(_a0: usize) -> usize {
    no() as usize
}
extern "win64" fn CloseFigure(_a0: usize) -> i32 {
    no()
}
extern "win64" fn CreateEnhMetaFileW(_a0: usize, _a1: usize, _a2: usize, _a3: usize) -> usize {
    no() as usize
}
extern "win64" fn DeleteEnhMetaFile(_a0: usize) -> i32 {
    no()
}
extern "win64" fn EndPath(_a0: usize) -> i32 {
    no()
}
extern "win64" fn EnumEnhMetaFile(_a0: usize, _a1: usize, _a2: usize, _a3: usize, _a4: usize) -> i32 {
    no()
}
extern "win64" fn ExtEscape(_a0: usize, _a1: i32, _a2: i32, _a3: usize, _a4: i32, _a5: usize) -> i32 {
    no()
}
extern "win64" fn FillPath(_a0: usize) -> i32 {
    no()
}
extern "win64" fn GdiComment(_a0: usize, _a1: u32, _a2: usize) -> i32 {
    no()
}
extern "win64" fn GetEnhMetaFileBits(_a0: usize, _a1: u32, _a2: usize) -> u32 {
    no() as u32
}
extern "win64" fn GetEnhMetaFileHeader(_a0: usize, _a1: u32, _a2: usize) -> u32 {
    no() as u32
}
extern "win64" fn GetOutlineTextMetricsW(_a0: usize, _a1: u32, _a2: usize) -> u32 {
    no() as u32
}
extern "win64" fn GetRegionData(_a0: usize, _a1: u32, _a2: usize) -> u32 {
    no() as u32
}
extern "win64" fn GetTextFaceA(_a0: usize, _a1: i32, _a2: usize) -> i32 {
    no()
}
extern "win64" fn PlayEnhMetaFile(_a0: usize, _a1: usize, _a2: usize) -> i32 {
    no()
}
extern "win64" fn PlayEnhMetaFileRecord(_a0: usize, _a1: usize, _a2: usize, _a3: u32) -> i32 {
    no()
}
extern "win64" fn SelectClipPath(_a0: usize, _a1: i32) -> i32 {
    no()
}
extern "win64" fn SetAbortProc(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn SetEnhMetaFileBits(_a0: u32, _a1: usize) -> usize {
    no() as usize
}
extern "win64" fn SetMiterLimit(_a0: usize, _a1: f32, _a2: usize) -> i32 {
    no()
}
extern "win64" fn StrokeAndFillPath(_a0: usize) -> i32 {
    no()
}
extern "win64" fn StrokePath(_a0: usize) -> i32 {
    no()
}
extern "win64" fn WidenPath(_a0: usize) -> i32 {
    no()
}

// ---- hid: Berichte von Eingabegeräten -----------------------------------------------------------

extern "win64" fn HidP_GetButtonCaps(_a0: i32, _a1: usize, _a2: usize, _a3: usize) -> i32 {
    HIDP_STATUS_NOT_IMPLEMENTED
}
extern "win64" fn HidP_GetLinkCollectionNodes(_a0: usize, _a1: usize, _a2: usize) -> i32 {
    HIDP_STATUS_NOT_IMPLEMENTED
}
extern "win64" fn HidP_GetScaledUsageValue(_a0: i32, _a1: u16, _a2: u16, _a3: u16, _a4: usize, _a5: usize, _a6: usize, _a7: u32) -> i32 {
    HIDP_STATUS_NOT_IMPLEMENTED
}
extern "win64" fn HidP_GetUsageValue(_a0: i32, _a1: u16, _a2: u16, _a3: u16, _a4: usize, _a5: usize, _a6: usize, _a7: u32) -> i32 {
    HIDP_STATUS_NOT_IMPLEMENTED
}
extern "win64" fn HidP_GetUsagesEx(_a0: i32, _a1: u16, _a2: usize, _a3: usize, _a4: usize, _a5: usize, _a6: u32) -> i32 {
    HIDP_STATUS_NOT_IMPLEMENTED
}
extern "win64" fn HidP_GetValueCaps(_a0: i32, _a1: usize, _a2: usize, _a3: usize) -> i32 {
    HIDP_STATUS_NOT_IMPLEMENTED
}

// ---- kernel32: Serielle Schnittstellen, Abbilder fremder Prozesse, Registerstände fremder Threads

extern "win64" fn ClearCommError(_a0: usize, _a1: usize, _a2: usize) -> i32 {
    no()
}
extern "win64" fn EscapeCommFunction(_a0: usize, _a1: u32) -> i32 {
    no()
}
extern "win64" fn GetCommModemStatus(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn GetCommState(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn GetThreadContext(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn K32QueryWorkingSetEx(_a0: usize, _a1: usize, _a2: u32) -> i32 {
    no()
}
extern "win64" fn PssCaptureSnapshot(_a0: usize, _a1: u32, _a2: u32, _a3: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn PssFreeSnapshot(_a0: usize, _a1: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn PssWalkMarkerCreate(_a0: usize, _a1: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn PssWalkMarkerFree(_a0: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn PssWalkSnapshot(_a0: usize, _a1: i32, _a2: usize, _a3: usize, _a4: u32) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn PurgeComm(_a0: usize, _a1: u32) -> i32 {
    no()
}
extern "win64" fn ReOpenFile(_a0: usize, _a1: u32, _a2: u32, _a3: u32) -> usize {
    no();
    usize::MAX // INVALID_HANDLE_VALUE
}
extern "win64" fn SetCommState(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn SetCommTimeouts(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn Wow64GetThreadContext(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn CreateConsoleScreenBuffer(_a0: u32, _a1: u32, _a2: usize, _a3: u32, _a4: usize) -> usize {
    no();
    usize::MAX // INVALID_HANDLE_VALUE
}
extern "win64" fn FillConsoleOutputCharacterA(_a0: usize, _a1: i8, _a2: u32, _a3: u32, _a4: usize) -> i32 {
    no()
}
extern "win64" fn GetCommMask(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn SetCommMask(_a0: usize, _a1: u32) -> i32 {
    no()
}
extern "win64" fn GetSystemFirmwareTable(_a0: u32, _a1: u32, _a2: usize, _a3: u32) -> u32 {
    no() as u32
}
extern "win64" fn PackageIdFromFullName(_a0: usize, _a1: u32, _a2: usize, _a3: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn ResizePseudoConsole(_a0: usize, _a1: u32) -> i32 {
    E_NOTIMPL
}
extern "win64" fn SetConsoleActiveScreenBuffer(_a0: usize) -> i32 {
    no()
}

// ---- mf: Media Foundation: Kameras --------------------------------------------------------------

extern "win64" fn MFCreateDeviceSource(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFEnumDeviceSources(_a0: usize, _a1: usize, _a2: usize) -> i32 {
    E_NOTIMPL
}

// ---- mfplat: Media Foundation: Grundfunktionen --------------------------------------------------

extern "win64" fn MFCreateAlignedMemoryBuffer(_a0: u32, _a1: u32, _a2: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateAsyncResult(_a0: usize, _a1: usize, _a2: usize, _a3: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateAttributes(_a0: usize, _a1: u32) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateDXGIDeviceManager(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateDXGISurfaceBuffer(_a0: usize, _a1: usize, _a2: u32, _a3: i32, _a4: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateEventQueue(_a0: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateMediaBufferWrapper(_a0: usize, _a1: u32, _a2: u32, _a3: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateMediaEvent(_a0: u32, _a1: usize, _a2: i32, _a3: usize, _a4: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateMediaType(_a0: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateMemoryBuffer(_a0: u32, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreatePresentationDescriptor(_a0: u32, _a1: usize, _a2: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateSample(_a0: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateStreamDescriptor(_a0: u32, _a1: u32, _a2: usize, _a3: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFCreateWaveFormatExFromMFMediaType(_a0: usize, _a1: usize, _a2: usize, _a3: u32) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFFrameRateToAverageTimePerFrame(_a0: u32, _a1: u32, _a2: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFInitMediaTypeFromWaveFormatEx(_a0: usize, _a1: usize, _a2: u32) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFLockDXGIDeviceManager(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFSerializeAttributesToStream(_a0: usize, _a1: u32, _a2: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFTEnumEx(_a0: u64, _b0: u64, _a1: u32, _a2: usize, _a3: usize, _a4: usize, _a5: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn MFUnlockDXGIDeviceManager() -> i32 {
    E_NOTIMPL
}

// ---- mfreadwrite: Media Foundation: Lesen -------------------------------------------------------

extern "win64" fn MFCreateSourceReaderFromMediaSource(_a0: usize, _a1: usize, _a2: usize) -> i32 {
    E_NOTIMPL
}

// ---- ncrypt: Schlüssel mit Hardware-Bestätigung -------------------------------------------------

extern "win64" fn NCryptCreateClaim(_a0: usize, _a1: usize, _a2: u32, _a3: usize, _a4: usize, _a5: u32, _a6: usize, _a7: u32) -> i32 {
    NTE_NOT_SUPPORTED
}
extern "win64" fn NCryptDecrypt(_a0: usize, _a1: usize, _a2: u32, _a3: usize, _a4: usize, _a5: u32, _a6: usize, _a7: u32) -> i32 {
    NTE_NOT_SUPPORTED
}

// ---- ndfapi: Netzwerkdiagnose -------------------------------------------------------------------

extern "win64" fn NdfCloseIncident(_a0: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn NdfCreateWebIncident(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn NdfExecuteDiagnosis(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}

// ---- netapi32: Benutzerverwaltung ---------------------------------------------------------------

extern "win64" fn NetLocalGroupDel(_a0: usize, _a1: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn NetUserDel(_a0: usize, _a1: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn NetUserSetInfo(_a0: usize, _a1: usize, _a2: u32, _a3: usize, _a4: usize) -> u32 {
    NOT_SUPPORTED
}

// ---- powrprof: Energiesparpläne (die verwaltet Nocta) -------------------------------------------

extern "win64" fn PowerRegisterForEffectivePowerModeNotifications(_a0: u32, _a1: usize, _a2: usize, _a3: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn PowerUnregisterFromEffectivePowerModeNotifications(_a0: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn PowerRegisterSuspendResumeNotification(_a0: u32, _a1: usize, _a2: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn PowerUnregisterSuspendResumeNotification(_a0: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn PowerGetActiveScheme(_a0: usize, _a1: usize) -> u32 {
    2 // ERROR_FILE_NOT_FOUND
}
extern "win64" fn PowerReadACValue(_a0: usize, _a1: usize, _a2: usize, _a3: usize, _a4: usize, _a5: usize, _a6: usize) -> u32 {
    2 // ERROR_FILE_NOT_FOUND
}
extern "win64" fn PowerReadDCValue(_a0: usize, _a1: usize, _a2: usize, _a3: usize, _a4: usize, _a5: usize, _a6: usize) -> u32 {
    2 // ERROR_FILE_NOT_FOUND
}

// ---- propsys: Eigenschaftsspeicher --------------------------------------------------------------

extern "win64" fn PSCreateMemoryPropertyStore(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn VariantCompare(_a0: usize, _a1: usize) -> i32 {
    no()
}

// ---- secur32: Anmeldungen (LSA) -----------------------------------------------------------------

extern "win64" fn LsaConnectUntrusted(_a0: usize) -> i32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn LsaDeregisterLogonProcess(_a0: usize) -> i32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn LsaFreeReturnBuffer(_a0: usize) -> i32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn LsaLogonUser(
    _a0: usize,
    _a1: usize,
    _a2: i32,
    _a3: u32,
    _a4: usize,
    _a5: u32,
    _a6: usize,
    _a7: usize,
    _a8: usize,
    _a9: usize,
    _a10: usize,
    _a11: usize,
    _a12: usize,
    _a13: usize,
) -> i32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn AcceptSecurityContext(
    _a0: usize,
    _a1: usize,
    _a2: usize,
    _a3: u32,
    _a4: u32,
    _a5: usize,
    _a6: usize,
    _a7: usize,
    _a8: usize,
) -> i32 {
    0x8009_0302_u32 as i32 // SEC_E_UNSUPPORTED_FUNCTION
}
extern "win64" fn LsaEnumerateLogonSessions(_a0: usize, _a1: usize) -> i32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn LsaGetLogonSessionData(_a0: usize, _a1: usize) -> i32 {
    STATUS_NOT_SUPPORTED
}

// ---- shell32: Oberfläche ------------------------------------------------------------------------

extern "win64" fn SHCreateAssociationRegistration(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn SHOpenFolderAndSelectItems(_a0: usize, _a1: u32, _a2: usize, _a3: u32) -> i32 {
    E_NOTIMPL
}
extern "win64" fn SHOpenWithDialog(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn Shell_NotifyIconGetRect(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn ExtractAssociatedIconW(_a0: usize, _a1: usize, _a2: usize) -> usize {
    no() as usize
}

// ---- shlwapi: Dateiströme und Registry-Reste ----------------------------------------------------

extern "win64" fn SHCreateStreamOnFileEx(_a0: usize, _a1: u32, _a2: u32, _a3: i32, _a4: usize, _a5: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn SHDeleteEmptyKeyW(_a0: usize, _a1: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn UrlCreateFromPathW(_a0: usize, _a1: usize, _a2: usize, _a3: u32) -> i32 {
    E_NOTIMPL
}

// ---- tbs: TPM -----------------------------------------------------------------------------------

extern "win64" fn Tbsi_GetDeviceInfo(_a0: u32, _a1: usize) -> u32 {
    TBS_E_TPM_NOT_FOUND
}
extern "win64" fn Tbsip_Submit_Command(_a0: usize, _a1: u32, _a2: u32, _a3: usize, _a4: u32, _a5: usize, _a6: usize) -> u32 {
    TBS_E_TPM_NOT_FOUND
}

// ---- tdh: Ereignisse der Ablaufverfolgung -------------------------------------------------------

extern "win64" fn TdhGetEventInformation(_a0: usize, _a1: u32, _a2: usize, _a3: usize, _a4: usize) -> u32 {
    NOT_SUPPORTED
}

// ---- uiautomationcore: Bedienungshilfen ---------------------------------------------------------

extern "win64" fn UiaDisconnectProvider(_a0: usize) -> i32 {
    E_NOTIMPL
}

// ---- user32: Dynamischer Datenaustausch (DDE) ---------------------------------------------------

extern "win64" fn DdeClientTransaction(_a0: usize, _a1: u32, _a2: usize, _a3: usize, _a4: u32, _a5: u32, _a6: u32, _a7: usize) -> usize {
    no() as usize
}
extern "win64" fn DdeConnect(_a0: u32, _a1: usize, _a2: usize, _a3: usize) -> usize {
    no() as usize
}
extern "win64" fn DdeCreateStringHandleW(_a0: u32, _a1: usize, _a2: i32) -> usize {
    no() as usize
}
extern "win64" fn DdeDisconnect(_a0: usize) -> i32 {
    no()
}
extern "win64" fn DdeFreeStringHandle(_a0: u32, _a1: usize) -> i32 {
    no()
}
extern "win64" fn DdeGetLastError(_a0: u32) -> u32 {
    DMLERR_SYS_ERROR
}
extern "win64" fn DdeInitializeW(_a0: usize, _a1: usize, _a2: u32, _a3: u32) -> u32 {
    DMLERR_SYS_ERROR
}
extern "win64" fn DdeUninitialize(_a0: u32) -> i32 {
    no()
}

// ---- userenv: App-Container ---------------------------------------------------------------------

extern "win64" fn DeriveAppContainerSidFromAppContainerName(_a0: usize, _a1: usize) -> i32 {
    E_NOTIMPL
}
extern "win64" fn DeleteProfileW(_a0: usize, _a1: usize, _a2: usize) -> i32 {
    no()
}

// ---- winhttp: Abrufe über WinHTTP ---------------------------------------------------------------

extern "win64" fn WinHttpCreateProxyResolver(_a0: usize, _a1: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn WinHttpFreeProxyResult(_a0: usize) {}
extern "win64" fn WinHttpGetProxyForUrlEx(_a0: usize, _a1: usize, _a2: usize, _a3: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn WinHttpGetProxyResult(_a0: usize, _a1: usize) -> u32 {
    NOT_SUPPORTED
}
extern "win64" fn WinHttpSetStatusCallback(_a0: usize, _a1: usize, _a2: u32, _a3: usize) -> usize {
    no();
    usize::MAX // WINHTTP_INVALID_STATUS_CALLBACK
}
extern "win64" fn WinHttpAddRequestHeaders(_a0: usize, _a1: usize, _a2: u32, _a3: u32) -> i32 {
    no()
}
extern "win64" fn WinHttpConnect(_a0: usize, _a1: usize, _a2: u16, _a3: u32) -> usize {
    no() as usize
}
extern "win64" fn WinHttpCrackUrl(_a0: usize, _a1: u32, _a2: u32, _a3: usize) -> i32 {
    no()
}
extern "win64" fn WinHttpOpenRequest(_a0: usize, _a1: usize, _a2: usize, _a3: usize, _a4: usize, _a5: usize, _a6: u32) -> usize {
    no() as usize
}
extern "win64" fn WinHttpQueryHeaders(_a0: usize, _a1: u32, _a2: usize, _a3: usize, _a4: usize, _a5: usize) -> i32 {
    no()
}
extern "win64" fn WinHttpReadData(_a0: usize, _a1: usize, _a2: u32, _a3: usize) -> i32 {
    no()
}
extern "win64" fn WinHttpReceiveResponse(_a0: usize, _a1: usize) -> i32 {
    no()
}
extern "win64" fn WinHttpSendRequest(_a0: usize, _a1: usize, _a2: u32, _a3: usize, _a4: u32, _a5: u32, _a6: usize) -> i32 {
    no()
}
extern "win64" fn WinHttpWriteData(_a0: usize, _a1: usize, _a2: u32, _a3: usize) -> i32 {
    no()
}

// ---- wininet: Zwischenspeicher des Internet Explorers -------------------------------------------

extern "win64" fn GetUrlCacheEntryInfoExW(_a0: usize, _a1: usize, _a2: usize, _a3: usize, _a4: usize, _a5: usize, _a6: u32) -> i32 {
    no()
}

// ---- wintrust: Kataloge -------------------------------------------------------------------------

extern "win64" fn CryptCATAdminAcquireContext(_a0: usize, _a1: usize, _a2: u32) -> i32 {
    no()
}
extern "win64" fn CryptCATAdminCalcHashFromFileHandle(_a0: usize, _a1: usize, _a2: usize, _a3: u32) -> i32 {
    no()
}

// ---- winusb: Zugriff auf USB-Geräte -------------------------------------------------------------

extern "win64" fn WinUsb_ControlTransfer(_a0: usize, _a1: u64, _a2: usize, _a3: u32, _a4: usize, _a5: usize) -> i32 {
    no()
}
extern "win64" fn WinUsb_GetOverlappedResult(_a0: usize, _a1: usize, _a2: usize, _a3: i32) -> i32 {
    no()
}
extern "win64" fn WinUsb_ResetPipe(_a0: usize, _a1: u8) -> i32 {
    no()
}
extern "win64" fn WinUsb_SetCurrentAlternateSetting(_a0: usize, _a1: u8) -> i32 {
    no()
}

// ---- ws2_32: Verzeichnis der Winsock-Anbieter ---------------------------------------------------

extern "win64" fn WSCEnumProtocols(_a0: usize, _a1: usize, _a2: usize, _a3: usize) -> i32 {
    -1 // SOCKET_ERROR
}
extern "win64" fn WSCGetProviderPath(_a0: usize, _a1: usize, _a2: usize, _a3: usize) -> i32 {
    -1 // SOCKET_ERROR
}

// ---- wtsapi32: Prozesse anderer Sitzungen -------------------------------------------------------

extern "win64" fn WTSEnumerateProcessesW(_a0: usize, _a1: u32, _a2: u32, _a3: usize, _a4: usize) -> i32 {
    no()
}

pub fn exports(dll: &str) -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    match dll {
        "advapi32" => t![
            AccessCheck,
            AddConditionalAce,
            AddMandatoryAce,
            CreateProcessAsUserW,
            CreateProcessWithTokenW,
            CreateRestrictedToken,
            CryptGetProvParam,
            CryptSetHashParam,
            CryptSignHashW,
            LogonUserW,
            LsaAddAccountRights,
            LsaClose,
            LsaOpenPolicy,
            SetThreadToken,
            SetTokenInformation,
            ImpersonateNamedPipeClient,
            CreateProcessWithLogonW,
            CryptDecrypt,
            CryptDestroyKey,
            CryptEnumProvidersW,
            CryptExportKey,
            CryptGetUserKey,
            OpenTraceW,
            SetEntriesInAclA,
            DeriveCapabilitySidsFromName
        ],
        "bthprops" => t![
            BluetoothEnableDiscovery,
            BluetoothEnableIncomingConnections,
            BluetoothGetRadioInfo,
            BluetoothIsConnectable,
            BluetoothSdpGetAttributeValue,
            BluetoothSdpGetContainerElementData
        ],
        "cfgmgr32" => t![CM_Register_Notification, CM_Unregister_Notification],
        "comctl32" => t![TaskDialogIndirect],
        "comdlg32" => t![PrintDlgExW],
        "crypt32" => t![CryptDecodeObjectEx, CryptEncodeObjectEx, PFXImportCertStore],
        "cryptui" => t![CryptUIDlgCertMgr, CryptUIDlgViewCertificateW],
        "dbghelp" => t![
            MiniDumpWriteDump,
            SymGetModuleInfo64,
            SymGetSearchPathW,
            SymSetSearchPathW,
            SymSrvGetFileIndexInfo,
            UnDecorateSymbolName,
            StackWalk64,
            SymFunctionTableAccess64
        ],
        "dcomp" => t![DCompositionCreateDevice, DCompositionCreateSurfaceHandle],
        "esent" => t![
            JetAttachDatabase2W,
            JetBeginSessionW,
            JetCloseTable,
            JetCreateInstanceW,
            JetGetTableColumnInfoW,
            JetInit,
            JetMove,
            JetOpenDatabaseW,
            JetOpenTableW,
            JetRetrieveColumn,
            JetSetSystemParameterW,
            JetTerm
        ],
        "fwpuclnt" => t![
            FwpmEngineClose0,
            FwpmEngineOpen0,
            FwpmFilterDeleteByKey0,
            FwpmProviderDeleteByKey0,
            FwpmSubLayerDeleteByKey0,
            FwpmTransactionAbort0,
            FwpmTransactionBegin0,
            FwpmTransactionCommit0
        ],
        "gdi32" => t![
            BeginPath,
            CancelDC,
            CloseEnhMetaFile,
            CloseFigure,
            CreateEnhMetaFileW,
            DeleteEnhMetaFile,
            EndPath,
            EnumEnhMetaFile,
            ExtEscape,
            FillPath,
            GdiComment,
            GetEnhMetaFileBits,
            GetEnhMetaFileHeader,
            GetOutlineTextMetricsW,
            GetRegionData,
            GetTextFaceA,
            PlayEnhMetaFile,
            PlayEnhMetaFileRecord,
            SelectClipPath,
            SetAbortProc,
            SetEnhMetaFileBits,
            SetMiterLimit,
            StrokeAndFillPath,
            StrokePath,
            WidenPath
        ],
        "hid" => t![
            HidP_GetButtonCaps,
            HidP_GetLinkCollectionNodes,
            HidP_GetScaledUsageValue,
            HidP_GetUsageValue,
            HidP_GetUsagesEx,
            HidP_GetValueCaps
        ],
        "kernel32" => t![
            ClearCommError,
            EscapeCommFunction,
            GetCommModemStatus,
            GetCommState,
            GetThreadContext,
            K32QueryWorkingSetEx,
            PssCaptureSnapshot,
            PssFreeSnapshot,
            PssWalkMarkerCreate,
            PssWalkMarkerFree,
            PssWalkSnapshot,
            PurgeComm,
            ReOpenFile,
            SetCommState,
            SetCommTimeouts,
            Wow64GetThreadContext,
            CreateConsoleScreenBuffer,
            FillConsoleOutputCharacterA,
            GetCommMask,
            SetCommMask,
            GetSystemFirmwareTable,
            PackageIdFromFullName,
            ResizePseudoConsole,
            SetConsoleActiveScreenBuffer
        ],
        "mf" => t![MFCreateDeviceSource, MFEnumDeviceSources],
        "mfplat" => t![
            MFCreateAlignedMemoryBuffer,
            MFCreateAsyncResult,
            MFCreateAttributes,
            MFCreateDXGIDeviceManager,
            MFCreateDXGISurfaceBuffer,
            MFCreateEventQueue,
            MFCreateMediaBufferWrapper,
            MFCreateMediaEvent,
            MFCreateMediaType,
            MFCreateMemoryBuffer,
            MFCreatePresentationDescriptor,
            MFCreateSample,
            MFCreateStreamDescriptor,
            MFCreateWaveFormatExFromMFMediaType,
            MFFrameRateToAverageTimePerFrame,
            MFInitMediaTypeFromWaveFormatEx,
            MFLockDXGIDeviceManager,
            MFSerializeAttributesToStream,
            MFTEnumEx,
            MFUnlockDXGIDeviceManager
        ],
        "mfreadwrite" => t![MFCreateSourceReaderFromMediaSource],
        "ncrypt" => t![NCryptCreateClaim, NCryptDecrypt],
        "ndfapi" => t![NdfCloseIncident, NdfCreateWebIncident, NdfExecuteDiagnosis],
        "netapi32" => t![NetLocalGroupDel, NetUserDel, NetUserSetInfo],
        "powrprof" => t![
            PowerRegisterForEffectivePowerModeNotifications,
            PowerUnregisterFromEffectivePowerModeNotifications,
            PowerRegisterSuspendResumeNotification,
            PowerUnregisterSuspendResumeNotification,
            PowerGetActiveScheme,
            PowerReadACValue,
            PowerReadDCValue
        ],
        "propsys" => t![PSCreateMemoryPropertyStore, VariantCompare],
        "secur32" => t![
            LsaConnectUntrusted,
            LsaDeregisterLogonProcess,
            LsaFreeReturnBuffer,
            LsaLogonUser,
            AcceptSecurityContext,
            LsaEnumerateLogonSessions,
            LsaGetLogonSessionData
        ],
        "shell32" => t![
            SHCreateAssociationRegistration,
            SHOpenFolderAndSelectItems,
            SHOpenWithDialog,
            Shell_NotifyIconGetRect,
            ExtractAssociatedIconW
        ],
        "shlwapi" => t![SHCreateStreamOnFileEx, SHDeleteEmptyKeyW, UrlCreateFromPathW],
        "tbs" => t![Tbsi_GetDeviceInfo, Tbsip_Submit_Command],
        "tdh" => t![TdhGetEventInformation],
        "uiautomationcore" => t![UiaDisconnectProvider],
        "user32" => t![
            DdeClientTransaction,
            DdeConnect,
            DdeCreateStringHandleW,
            DdeDisconnect,
            DdeFreeStringHandle,
            DdeGetLastError,
            DdeInitializeW,
            DdeUninitialize
        ],
        "userenv" => t![DeriveAppContainerSidFromAppContainerName, DeleteProfileW],
        "winhttp" => t![
            WinHttpCreateProxyResolver,
            WinHttpFreeProxyResult,
            WinHttpGetProxyForUrlEx,
            WinHttpGetProxyResult,
            WinHttpSetStatusCallback,
            WinHttpAddRequestHeaders,
            WinHttpConnect,
            WinHttpCrackUrl,
            WinHttpOpenRequest,
            WinHttpQueryHeaders,
            WinHttpReadData,
            WinHttpReceiveResponse,
            WinHttpSendRequest,
            WinHttpWriteData
        ],
        "wininet" => t![GetUrlCacheEntryInfoExW],
        "wintrust" => t![CryptCATAdminAcquireContext, CryptCATAdminCalcHashFromFileHandle],
        "winusb" => t![WinUsb_ControlTransfer, WinUsb_GetOverlappedResult, WinUsb_ResetPipe, WinUsb_SetCurrentAlternateSetting],
        "ws2_32" => t![WSCEnumProtocols, WSCGetProviderPath],
        "wtsapi32" => t![WTSEnumerateProcessesW],
        _ => Vec::new(),
    }
}
