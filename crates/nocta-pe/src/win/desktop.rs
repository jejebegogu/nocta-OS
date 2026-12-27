//! Schnittstellen zur Windows-Oberfläche, die es in Nocta so nicht gibt: Visual Styles
//! (uxtheme), Desktop Window Manager (dwmapi), DPI-Skalierung (shcore und user32 *ForDpi),
//! Eingabemethoden (imm32) und Gesten. Programme fragen sie ab und schalten bei „nicht aktiv“
//! auf die klassische Darstellung um. Gepuffertes Zeichnen (BufferedPaint) ist echt umgesetzt.
//!
//! Quelle: Microsoft-Dokumentation der jeweiligen Funktionen.
//! Grundsatz: Nichts meldet Erfolg für eine Wirkung, die nicht eintritt. „Themen aus“, „DWM-
//! Komposition aus“, 96 dpi und „kein IME“ sind die ehrlichen Antworten (KI-PE-015).

#![allow(non_snake_case)]

use super::gdi32::api as g;
use super::kernel32::{Bool, FALSE, TRUE};
use crate::{teb, wow};
use std::collections::HashMap;
use std::sync::Mutex;

type HResult = u32;
const S_OK: HResult = 0;
const E_INVALIDARG: HResult = 0x8007_0057;
const E_HANDLE: HResult = 0x8007_0006;
const DWM_E_COMPOSITIONDISABLED: HResult = 0x8026_3001;

// ---- uxtheme -------------------------------------------------------------------------------

extern "win64" fn IsThemeActive() -> Bool {
    FALSE
}
extern "win64" fn IsAppThemed() -> Bool {
    FALSE
}
extern "win64" fn IsCompositionActive() -> Bool {
    FALSE
}
extern "win64" fn GetThemeAppProperties() -> u32 {
    0
}
extern "win64" fn SetThemeAppProperties(_f: u32) {}
/// Ohne aktives Thema gibt es keine Themendaten (NULL, wie unter Windows im klassischen Modus)
extern "win64" fn OpenThemeData(_hwnd: usize, _classes: usize) -> usize {
    teb::set_last_error(0x8007_0490); // E_PROP_ID_UNSUPPORTED (ERROR_NOT_FOUND)
    0
}
extern "win64" fn OpenThemeDataEx(hwnd: usize, classes: usize, _flags: u32) -> usize {
    OpenThemeData(hwnd, classes)
}
extern "win64" fn OpenThemeDataForDpi(hwnd: usize, classes: usize, _dpi: u32) -> usize {
    OpenThemeData(hwnd, classes)
}
/// Ohne Design gibt es keine gültigen Handles, nach denen sich fragen ließe
extern "win64" fn GetThemePartSize(_h: usize, _dc: usize, _part: i32, _state: i32, _rect: usize, _kind: u32, _size: usize) -> HResult {
    E_HANDLE
}
extern "win64" fn GetThemeBackgroundContentRect(
    _h: usize,
    _dc: usize,
    _part: i32,
    _state: i32,
    _bounds: usize,
    _content: usize,
) -> HResult {
    E_HANDLE
}
extern "win64" fn CloseThemeData(h: usize) -> HResult {
    if h == 0 {
        E_HANDLE
    } else {
        S_OK
    }
}
extern "win64" fn GetWindowTheme(_hwnd: usize) -> usize {
    0
}
extern "win64" fn SetWindowTheme(_hwnd: usize, _app: usize, _ids: usize) -> HResult {
    S_OK // ohne Thema hat die Auswahl keine Wirkung: Windows meldet im klassischen Modus ebenso S_OK
}
extern "win64" fn EnableThemeDialogTexture(_hwnd: usize, _flags: u32) -> HResult {
    S_OK
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn DrawThemeTextEx(
    _t: usize,
    _hdc: usize,
    _p: i32,
    _s: i32,
    _text: usize,
    _n: i32,
    _f: u32,
    _r: usize,
    _o: usize,
) -> HResult {
    E_HANDLE
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn DrawThemeBackground(_t: usize, _hdc: usize, _p: i32, _s: i32, _r: usize, _clip: usize) -> HResult {
    E_HANDLE
}

// Gepuffertes Zeichnen: eigener Speicher-DC in Größe des Ziels (gleiche Koordinaten), beim Ende
// wird das Rechteck ins Ziel kopiert.
struct Buffer {
    target: usize,
    rect: [i32; 4],
    dc: usize,
    bitmap: usize,
    old: usize,
}
static BUFFERS: Mutex<Option<(usize, HashMap<usize, Buffer>)>> = Mutex::new(None);

extern "win64" fn BufferedPaintInit() -> HResult {
    S_OK
}
extern "win64" fn BufferedPaintUnInit() -> HResult {
    S_OK
}

unsafe extern "win64" fn BeginBufferedPaint(target: usize, rc: *const i32, _format: u32, _params: usize, out_dc: *mut u8) -> usize {
    if rc.is_null() || out_dc.is_null() {
        return 0;
    }
    let r = [*rc, *rc.add(1), *rc.add(2), *rc.add(3)];
    let (w, h) = (r[2].max(1), r[3].max(1));
    if r[2] <= r[0] || r[3] <= r[1] {
        return 0;
    }
    let dc = g::memory_dc();
    let bitmap = g::bitmap_from_pixels(w, h, vec![0; (w * h) as usize]);
    let old = g::select(dc, bitmap);
    // Inhalt des Ziels übernehmen, damit nicht gezeichnete Teile erhalten bleiben
    g::blit(dc, r[0], r[1], r[2] - r[0], r[3] - r[1], target, r[0], r[1]);
    wow::put_ptr(out_dc, dc);
    let mut b = BUFFERS.lock().unwrap();
    let t = b.get_or_insert_with(|| (0x5300_0000, HashMap::new()));
    t.0 += 4;
    t.1.insert(t.0, Buffer { target, rect: r, dc, bitmap, old });
    t.0
}

extern "win64" fn EndBufferedPaint(h: usize, update: Bool) -> HResult {
    let Some(b) = BUFFERS.lock().unwrap().as_mut().and_then(|t| t.1.remove(&h)) else { return E_HANDLE };
    if update != 0 {
        let r = b.rect;
        g::blit(b.target, r[0], r[1], r[2] - r[0], r[3] - r[1], b.dc, r[0], r[1]);
    }
    g::select(b.dc, b.old);
    g::delete_dc(b.dc);
    super::gdi32::delete_object(b.bitmap);
    S_OK
}

/// BufferedPaintSetAlpha: Alpha im Rechteck (NULL = ganzer Puffer) setzen. Unsere Bitmaps sind
/// beim Kopieren ins Ziel deckend; das Setzen hat für die Ausgabe keine sichtbare Wirkung.
extern "win64" fn BufferedPaintSetAlpha(h: usize, _rc: usize, _alpha: u8) -> HResult {
    if BUFFERS.lock().unwrap().as_ref().is_some_and(|t| t.1.contains_key(&h)) {
        S_OK
    } else {
        E_HANDLE
    }
}
extern "win64" fn BufferedPaintClear(h: usize, _rc: usize) -> HResult {
    BufferedPaintSetAlpha(h, 0, 0)
}
unsafe extern "win64" fn GetBufferedPaintTargetDC(h: usize) -> usize {
    BUFFERS.lock().unwrap().as_ref().and_then(|t| t.1.get(&h).map(|b| b.target)).unwrap_or(0)
}
/// Animationen beim Zustandswechsel: keine (die Steuerelemente zeichnen den Endzustand direkt)
extern "win64" fn BufferedPaintRenderAnimation(_hwnd: usize, _hdc: usize) -> Bool {
    FALSE
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn BeginBufferedAnimation(
    _hwnd: usize,
    _hdc: usize,
    _rc: usize,
    _f: u32,
    _pp: usize,
    _ap: usize,
    from: *mut u8,
    to: *mut u8,
) -> usize {
    if !from.is_null() {
        wow::put_ptr(from, 0);
    }
    if !to.is_null() {
        wow::put_ptr(to, 0);
    }
    0
}
extern "win64" fn EndBufferedAnimation(_h: usize, _update: Bool) -> HResult {
    S_OK
}
extern "win64" fn BufferedPaintStopAllAnimations(_hwnd: usize) -> HResult {
    S_OK
}

pub fn uxtheme_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        IsThemeActive,
        IsAppThemed,
        IsCompositionActive,
        GetThemeAppProperties,
        SetThemeAppProperties,
        OpenThemeData,
        OpenThemeDataEx,
        OpenThemeDataForDpi,
        CloseThemeData,
        GetThemePartSize,
        GetThemeBackgroundContentRect,
        GetWindowTheme,
        SetWindowTheme,
        EnableThemeDialogTexture,
        DrawThemeTextEx,
        DrawThemeBackground,
        BufferedPaintInit,
        BufferedPaintUnInit,
        BeginBufferedPaint,
        EndBufferedPaint,
        BufferedPaintSetAlpha,
        BufferedPaintClear,
        GetBufferedPaintTargetDC,
        BufferedPaintRenderAnimation,
        BeginBufferedAnimation,
        EndBufferedAnimation,
        BufferedPaintStopAllAnimations,
    ]
}

// ---- dwmapi --------------------------------------------------------------------------------
// Windows-Programme sehen keinen DWM: Rahmen und Schatten zeichnet der Nocta-Compositor selbst.

unsafe extern "win64" fn DwmIsCompositionEnabled(out: *mut Bool) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    *out = FALSE;
    S_OK
}
extern "win64" fn DwmSetWindowAttribute(_hwnd: usize, _attr: u32, _p: usize, _n: u32) -> HResult {
    DWM_E_COMPOSITIONDISABLED
}
extern "win64" fn DwmGetWindowAttribute(_hwnd: usize, _attr: u32, _p: usize, _n: u32) -> HResult {
    DWM_E_COMPOSITIONDISABLED
}
extern "win64" fn DwmGetColorizationColor(_c: usize, _opaque: usize) -> HResult {
    DWM_E_COMPOSITIONDISABLED
}
/// Rahmen in den Client-Bereich ziehen. Rundum negativ heißt „alles“: Dann zählt die Deckkraft der
/// Pixel. Das gibt es bei uns nur für Aufklappfenster, Rahmen und Titelleiste zeichnet Nocta selbst.
unsafe extern "win64" fn DwmExtendFrameIntoClientArea(hwnd: usize, margins: *const [i32; 4]) -> HResult {
    if margins.as_ref().is_some_and(|m| m.contains(&-1)) && super::user32::overlay_alpha(hwnd, true) {
        return S_OK;
    }
    DWM_E_COMPOSITIONDISABLED
}
/// DWM_BLURBEHIND { DWORD dwFlags; BOOL fEnable; HRGN; BOOL }. Weichgezeichnet wird nichts; die
/// Deckkraft der Pixel gilt danach wie bei DwmExtendFrameIntoClientArea.
unsafe extern "win64" fn DwmEnableBlurBehindWindow(hwnd: usize, blur: *const [u32; 2]) -> HResult {
    const DWM_BB_ENABLE: u32 = 1;
    match blur.as_ref() {
        Some([flags, on]) if flags & DWM_BB_ENABLE != 0 && super::user32::overlay_alpha(hwnd, *on != 0) => S_OK,
        _ => DWM_E_COMPOSITIONDISABLED,
    }
}
unsafe extern "win64" fn DwmDefWindowProc(_hwnd: usize, _msg: u32, _wp: usize, _lp: isize, result: *mut u8) -> Bool {
    if !result.is_null() {
        wow::put_ptr(result, 0);
    }
    FALSE
}
extern "win64" fn DwmGetCompositionTimingInfo(_hwnd: usize, _info: usize) -> HResult {
    DWM_E_COMPOSITIONDISABLED
}
extern "win64" fn DwmFlush() -> HResult {
    S_OK
}

pub fn dwmapi_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        DwmIsCompositionEnabled,
        DwmSetWindowAttribute,
        DwmGetWindowAttribute,
        DwmGetCompositionTimingInfo,
        DwmGetColorizationColor,
        DwmExtendFrameIntoClientArea,
        DwmEnableBlurBehindWindow,
        DwmDefWindowProc,
        DwmFlush,
    ]
}

// ---- DPI (shcore, user32) ------------------------------------------------------------------
// Windows-Programme laufen mit 96 dpi; die Skalierung übernimmt der Compositor.

const DPI: u32 = 96;
/// DPI_AWARENESS_CONTEXT_UNAWARE
const CONTEXT_UNAWARE: usize = usize::MAX; // -1

unsafe extern "win64" fn GetDpiForMonitor(_mon: usize, _kind: u32, x: *mut u32, y: *mut u32) -> HResult {
    if x.is_null() || y.is_null() {
        return E_INVALIDARG;
    }
    *x = DPI;
    *y = DPI;
    S_OK
}
unsafe extern "win64" fn GetProcessDpiAwareness(_p: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    *out = 0; // PROCESS_DPI_UNAWARE
    S_OK
}
extern "win64" fn SetProcessDpiAwareness(_v: u32) -> HResult {
    0x8007_0005 // E_ACCESSDENIED: Einstellung steht fest (wie nach Manifest)
}
unsafe extern "win64" fn GetScaleFactorForMonitor(_mon: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    *out = 100; // SCALE_100_PERCENT
    S_OK
}

pub fn shcore_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v: super::ExportTable = t![GetDpiForMonitor, GetProcessDpiAwareness, SetProcessDpiAwareness, GetScaleFactorForMonitor];
    // api-ms-win-shcore-obsolete-l1-1-0: dieselbe Funktion wie in shell32
    v.extend(super::shell32::exports().into_iter().filter(|(n, _)| *n == "CommandLineToArgvW"));
    v
}

extern "win64" fn GetDpiForWindow(_hwnd: usize) -> u32 {
    DPI
}
pub(super) extern "win64" fn GetDpiForSystem() -> u32 {
    DPI
}
extern "win64" fn SetProcessDPIAware() -> Bool {
    TRUE
}
extern "win64" fn IsProcessDPIAware() -> Bool {
    FALSE
}
extern "win64" fn SetThreadDpiAwarenessContext(_c: usize) -> usize {
    CONTEXT_UNAWARE
}
extern "win64" fn GetThreadDpiAwarenessContext() -> usize {
    CONTEXT_UNAWARE
}
extern "win64" fn GetWindowDpiAwarenessContext(_hwnd: usize) -> usize {
    CONTEXT_UNAWARE
}
extern "win64" fn AreDpiAwarenessContextsEqual(a: usize, b: usize) -> Bool {
    (a as u32 == b as u32) as Bool
}
/// DPI_AWARENESS: INVALID -1, UNAWARE 0, SYSTEM_AWARE 1, PER_MONITOR_AWARE 2
extern "win64" fn GetAwarenessFromDpiAwarenessContext(c: usize) -> i32 {
    match c as u32 as i32 {
        -1 | -5 => 0, // DPI_AWARENESS_CONTEXT_UNAWARE und …_UNAWARE_GDISCALED
        -2 => 1,
        -3 | -4 => 2,
        _ => -1,
    }
}
extern "win64" fn SetProcessDpiAwarenessContext(_c: usize) -> Bool {
    teb::set_last_error(5);
    FALSE
}
/// Ohne Skalierung sind physische und logische Koordinaten gleich
extern "win64" fn PhysicalToLogicalPoint(_hwnd: usize, _p: usize) -> Bool {
    TRUE
}
extern "win64" fn LogicalToPhysicalPoint(_hwnd: usize, _p: usize) -> Bool {
    TRUE
}
extern "win64" fn GetSystemMetricsForDpi(i: i32, _dpi: u32) -> i32 {
    super::user32::system_metric(i)
}
unsafe extern "win64" fn SystemParametersInfoForDpi(action: u32, u: u32, pv: *mut u8, ini: u32, _dpi: u32) -> Bool {
    super::sysparams::spi_w(action, u, pv, ini)
}
unsafe extern "win64" fn AdjustWindowRectExForDpi(r: *mut u8, style: u32, menu: i32, ex: u32, _dpi: u32) -> Bool {
    super::user32::adjust_window_rect(r, style, menu, ex)
}
// Gesten (Touch): keine Gesteneingabe, Konfiguration wird angenommen
extern "win64" fn SetGestureConfig(_hwnd: usize, _r: u32, _n: u32, _cfg: usize, _size: u32) -> Bool {
    TRUE
}
extern "win64" fn GetGestureInfo(_h: usize, _info: usize) -> Bool {
    teb::set_last_error(6);
    FALSE
}
extern "win64" fn CloseGestureInfoHandle(_h: usize) -> Bool {
    TRUE
}

// ---- Fensterstation und Desktop -------------------------------------------------------------
// Es gibt genau eine Fensterstation „WinSta0“ mit dem Desktop „Default“ (die Wayland-Sitzung).
// Die Handles sind feste Kennungen; Schließen ist erlaubt und folgenlos.

const HWINSTA: usize = 0x5753_0010;
const HDESK: usize = 0x4453_0010;

extern "win64" fn GetProcessWindowStation() -> usize {
    HWINSTA
}
extern "win64" fn GetThreadDesktop(tid: u32) -> usize {
    if tid == 0 {
        teb::set_last_error(87);
        return 0;
    }
    HDESK
}
extern "win64" fn OpenInputDesktop(_flags: u32, _inherit: Bool, _access: u32) -> usize {
    HDESK
}
unsafe extern "win64" fn OpenDesktopW(name: *const u16, _flags: u32, _inherit: Bool, _access: u32) -> usize {
    match super::fs::str_w(name) {
        Some(n) if n.eq_ignore_ascii_case("default") => HDESK,
        _ => {
            teb::set_last_error(2);
            0
        }
    }
}
unsafe extern "win64" fn OpenDesktopA(name: *const u8, _flags: u32, _inherit: Bool, _access: u32) -> usize {
    if !name.is_null() && super::cstr_bytes(name).eq_ignore_ascii_case(b"default") {
        return HDESK;
    }
    teb::set_last_error(2);
    0
}
extern "win64" fn CloseDesktop(h: usize) -> Bool {
    (h == HDESK) as Bool
}
extern "win64" fn SwitchDesktop(h: usize) -> Bool {
    (h == HDESK) as Bool
}
extern "win64" fn SetThreadDesktop(h: usize) -> Bool {
    (h == HDESK) as Bool
}
extern "win64" fn CloseWindowStation(h: usize) -> Bool {
    (h == HWINSTA) as Bool
}

/// GetUserObjectInformationW(h, Index, Puffer, Länge, nötig*): UOI_FLAGS (1), UOI_NAME (2),
/// UOI_TYPE (3), UOI_IO (6)
unsafe extern "win64" fn GetUserObjectInformationW(h: usize, index: i32, buf: *mut u8, len: u32, needed: *mut u32) -> Bool {
    let desk = match h {
        HDESK => true,
        HWINSTA => false,
        _ => {
            teb::set_last_error(6); // ERROR_INVALID_HANDLE
            return FALSE;
        }
    };
    let bytes: Vec<u8> = match index {
        1 => {
            // USEROBJECTFLAGS {fInherit, fReserved, dwFlags}; WSF_VISIBLE bei der Station
            [0u32, 0, if desk { 0 } else { 1 }].iter().flat_map(|v| v.to_le_bytes()).collect()
        }
        2 | 3 => {
            let s = match (index, desk) {
                (2, true) => "Default",
                (2, false) => "WinSta0",
                (_, true) => "Desktop",
                _ => "WindowStation",
            };
            s.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect()
        }
        6 if desk => 1u32.to_le_bytes().to_vec(),
        _ => {
            teb::set_last_error(87);
            return FALSE;
        }
    };
    if !needed.is_null() {
        *needed = bytes.len() as u32;
    }
    if buf.is_null() || (len as usize) < bytes.len() {
        teb::set_last_error(122); // ERROR_INSUFFICIENT_BUFFER
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes.len());
    TRUE
}

/// Nur UOI_TIMERPROC_EXCEPTION_SUPPRESSION (7) auf dem eigenen Prozess mit FALSE: Ausnahmen in
/// Zeitgeber-Rückrufen verschluckt Nocta ohnehin nie. Das Verschlucken selbst gibt es nicht.
unsafe extern "win64" fn SetUserObjectInformationW(_h: usize, index: i32, info: *const u8, len: u32) -> Bool {
    if info.is_null() || len < 4 || index != 7 {
        teb::set_last_error(87);
        return FALSE;
    }
    if (info as *const u32).read_unaligned() != 0 {
        teb::set_last_error(120); // ERROR_CALL_NOT_IMPLEMENTED
        return FALSE;
    }
    TRUE
}
/// Zeigereingaben (WM_POINTER…) aus der Maus erzeugen wir nicht; das Programm bekommt WM_MOUSE…
extern "win64" fn EnableMouseInPointer(on: Bool) -> Bool {
    if on != 0 {
        teb::set_last_error(120);
        return FALSE;
    }
    TRUE
}
extern "win64" fn IsMouseInPointerEnabled() -> Bool {
    FALSE
}

pub fn user32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetProcessWindowStation,
        GetThreadDesktop,
        OpenInputDesktop,
        OpenDesktopW,
        OpenDesktopA,
        CloseDesktop,
        SwitchDesktop,
        SetThreadDesktop,
        CloseWindowStation,
        GetUserObjectInformationW,
        SetUserObjectInformationW,
        EnableMouseInPointer,
        IsMouseInPointerEnabled,
        GetDpiForWindow,
        GetDpiForSystem,
        SetProcessDPIAware,
        IsProcessDPIAware,
        SetThreadDpiAwarenessContext,
        GetThreadDpiAwarenessContext,
        GetWindowDpiAwarenessContext,
        AreDpiAwarenessContextsEqual,
        GetAwarenessFromDpiAwarenessContext,
        SetProcessDpiAwarenessContext,
        PhysicalToLogicalPoint,
        LogicalToPhysicalPoint,
        GetSystemMetricsForDpi,
        SystemParametersInfoForDpi,
        AdjustWindowRectExForDpi,
        SetGestureConfig,
        GetGestureInfo,
        CloseGestureInfoHandle,
    ]
}

// ---- imm32 ---------------------------------------------------------------------------------
// Texteingabe läuft über den Compositor (Wayland, fertige Zeichen in WM_CHAR); Windows-
// Programme sehen keinen IME.

extern "win64" fn ImmGetContext(_hwnd: usize) -> usize {
    0
}
/// Einen IME gibt es im Programm nie, also ist er auch abgeschaltet
extern "win64" fn ImmDisableIME(_thread: u32) -> Bool {
    TRUE
}
extern "win64" fn ImmReleaseContext(_hwnd: usize, _c: usize) -> Bool {
    TRUE
}
extern "win64" fn ImmIsIME(_hkl: usize) -> Bool {
    FALSE
}
extern "win64" fn ImmAssociateContext(_hwnd: usize, _c: usize) -> usize {
    0
}
extern "win64" fn ImmAssociateContextEx(_hwnd: usize, _c: usize, _f: u32) -> Bool {
    TRUE
}
extern "win64" fn ImmGetConversionStatus(_c: usize, _a: usize, _b: usize) -> Bool {
    FALSE
}
extern "win64" fn ImmSetConversionStatus(_c: usize, _a: u32, _b: u32) -> Bool {
    FALSE
}
extern "win64" fn ImmSetOpenStatus(_c: usize, _o: Bool) -> Bool {
    FALSE
}
extern "win64" fn ImmGetOpenStatus(_c: usize) -> Bool {
    FALSE
}
extern "win64" fn ImmSetCompositionWindow(_c: usize, _p: usize) -> Bool {
    FALSE
}
extern "win64" fn ImmGetDefaultIMEWnd(_hwnd: usize) -> usize {
    0
}

// Eingabemethoden laufen über den Compositor; ein IMM-Kontext entsteht nie, also gibt es auch nie
// Vorschlagslisten oder einen halbfertigen Text darin.
extern "win64" fn ImmCreateContext() -> usize {
    0
}
extern "win64" fn ImmDestroyContext(_c: usize) -> Bool {
    FALSE
}
extern "win64" fn ImmNotifyIME(_c: usize, _action: u32, _index: u32, _value: u32) -> Bool {
    FALSE
}
extern "win64" fn ImmGetCompositionStringW(_c: usize, _index: u32, _out: usize, _size: u32) -> i32 {
    0
}
extern "win64" fn ImmSetCompositionStringW(_c: usize, _index: u32, _comp: usize, _n: u32, _read: usize, _m: u32) -> Bool {
    FALSE
}
extern "win64" fn ImmGetCandidateListW(_c: usize, _index: u32, _out: usize, _size: u32) -> u32 {
    0
}
extern "win64" fn ImmGetCandidateListCountW(_c: usize, _count: usize) -> u32 {
    0
}
extern "win64" fn ImmSetCandidateWindow(_c: usize, _form: usize) -> Bool {
    FALSE
}
extern "win64" fn ImmGetCompositionFontW(_c: usize, _font: usize) -> Bool {
    FALSE
}
extern "win64" fn ImmGetProperty(_hkl: usize, _index: u32) -> u32 {
    0
}
extern "win64" fn ImmGetIMEFileNameW(_hkl: usize, _out: usize, _n: u32) -> u32 {
    0
}
extern "win64" fn ImmGetIMEFileNameA(_hkl: usize, _out: usize, _n: u32) -> u32 {
    0
}

pub fn imm32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        ImmGetContext,
        ImmCreateContext,
        ImmDestroyContext,
        ImmNotifyIME,
        ImmGetCompositionStringW,
        ImmSetCompositionStringW,
        ImmGetCandidateListW,
        ImmGetCandidateListCountW,
        ImmSetCandidateWindow,
        ImmGetCompositionFontW,
        ImmGetProperty,
        ImmGetIMEFileNameA,
        ImmGetIMEFileNameW,
        ImmReleaseContext,
        ImmDisableIME,
        ImmIsIME,
        ImmAssociateContext,
        ImmAssociateContextEx,
        ImmGetConversionStatus,
        ImmSetConversionStatus,
        ImmSetOpenStatus,
        ImmGetOpenStatus,
        ImmSetCompositionWindow,
        ImmGetDefaultIMEWnd,
    ]
}
