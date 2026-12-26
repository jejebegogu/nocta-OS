//! user32: SystemParametersInfo (Systemeinstellungen der Oberfläche).
//!
//! Quelle: Microsoft-Dokumentation zu SystemParametersInfoW, NONCLIENTMETRICSW, LOGFONTW,
//! HIGHCONTRASTW. Die Werte beschreiben die Nocta-Oberfläche für Windows-Programme
//! (Schrift „Segoe UI“ 9 pt bei 96 dpi; der Nocta-Compositor ersetzt sie beim Zeichnen durch die
//! Systemschrift). Ändern (SPI_SET*) ist nicht möglich und wird abgelehnt.

#![allow(non_snake_case)]

use super::kernel32::{Bool, FALSE, TRUE};
use crate::{teb, wow};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_ACCESS_DENIED: u32 = 5; // auch für unbekannte Aktionen: nicht ERROR_INVALID_PARAMETER

/// LOGFONTW (92 Byte) für Segoe UI in `px` Pixel Höhe
unsafe fn logfont(out: *mut u8, px: i32, weight: i32) {
    std::ptr::write_bytes(out, 0, 92);
    std::ptr::write_unaligned(out as *mut i32, -px); // lfHeight (negativ = Zeichenhöhe)
    std::ptr::write_unaligned(out.add(16) as *mut i32, weight);
    *out.add(23) = 1; // lfCharSet DEFAULT_CHARSET
    *out.add(26) = 5; // lfQuality CLEARTYPE_QUALITY
    super::fs::put_w("Segoe UI", out.add(28) as *mut u16, 32);
}

/// NONCLIENTMETRICSW: cbSize, BorderWidth, ScrollWidth/Height, CaptionWidth/Height, CaptionFont,
/// SmCaptionWidth/Height, SmCaptionFont, MenuWidth/Height, MenuFont, StatusFont, MessageFont,
/// PaddedBorderWidth (ab Vista; 504 Byte, sonst 500)
unsafe fn nonclient(out: *mut u8, size: u32) -> bool {
    if size != 500 && size != 504 {
        return false;
    }
    let sb = super::user32::scroll_size();
    let d = |o: usize, v: i32| std::ptr::write_unaligned(out.add(o) as *mut i32, v);
    std::ptr::write_unaligned(out as *mut u32, size);
    d(4, 1); // iBorderWidth
    d(8, sb); // iScrollWidth
    d(12, sb); // iScrollHeight
    d(16, 36); // iCaptionWidth
    d(20, 22); // iCaptionHeight
    logfont(out.add(24), 12, 400); // lfCaptionFont
    d(116, 22); // iSmCaptionWidth
    d(120, 22); // iSmCaptionHeight
    logfont(out.add(124), 12, 400); // lfSmCaptionFont
    d(216, 19); // iMenuWidth
    d(220, 19); // iMenuHeight
    logfont(out.add(224), 12, 400); // lfMenuFont
    logfont(out.add(316), 12, 400); // lfStatusFont
    logfont(out.add(408), 12, 400); // lfMessageFont
    if size == 504 {
        d(500, 0); // iPaddedBorderWidth
    }
    true
}

pub(crate) unsafe fn spi_w(action: u32, uparam: u32, pv: *mut u8, ini: u32) -> Bool {
    SystemParametersInfoW(action, uparam, pv, ini)
}

unsafe extern "win64" fn SystemParametersInfoW(action: u32, uparam: u32, pv: *mut u8, _ini: u32) -> Bool {
    let put_u32 = |v: u32| {
        if !pv.is_null() {
            std::ptr::write_unaligned(pv as *mut u32, v);
        }
    };
    let put_bool = |b: bool| put_u32(b as u32);
    match action {
        0x0030 => {
            // SPI_GETWORKAREA: ganzer Bildschirm abzüglich der Nocta-Leiste oben
            if pv.is_null() {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return FALSE;
            }
            let (w, h) = super::user32::screen_size();
            for (i, v) in [0, 0, w, h].iter().enumerate() {
                std::ptr::write_unaligned(pv.add(4 * i) as *mut i32, *v);
            }
        }
        0x0029 => {
            // SPI_GETNONCLIENTMETRICS
            if pv.is_null() || !nonclient(pv, std::ptr::read_unaligned(pv as *const u32)) {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return FALSE;
            }
        }
        0x001F => {
            // SPI_GETICONTITLELOGFONT
            if pv.is_null() {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return FALSE;
            }
            logfont(pv, 12, 400);
        }
        0x0042 => {
            // SPI_GETHIGHCONTRAST: HIGHCONTRASTW {cbSize, dwFlags, lpszDefaultScheme}
            if pv.is_null() {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return FALSE;
            }
            std::ptr::write_unaligned(pv.add(4) as *mut u32, 0x2); // HCF_AVAILABLE, nicht an
            wow::put_ptr(pv.add(8), 0);
        }
        0x0048 => {
            // SPI_GETANIMATION: ANIMATIONINFO {cbSize, iMinAnimate}; Nocta bewegt Fenster beim Verkleinern
            if pv.is_null() || std::ptr::read_unaligned(pv as *const u32) != 8 {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return FALSE;
            }
            std::ptr::write_unaligned(pv.add(4) as *mut u32, 1);
        }
        0x0068 => put_u32(3),                          // SPI_GETWHEELSCROLLLINES
        0x006C => put_u32(3),                          // SPI_GETWHEELSCROLLCHARS
        0x0066 => put_u32(400),                        // SPI_GETMOUSEHOVERTIME
        0x0062 | 0x0064 => put_u32(4),                 // SPI_GETMOUSEHOVERWIDTH/HEIGHT
        0x006A => put_u32(400),                        // SPI_GETMENUSHOWDELAY
        0x0016 => put_u32(1),                          // SPI_GETKEYBOARDDELAY
        0x000A => put_u32(31),                         // SPI_GETKEYBOARDSPEED
        0x0026 => put_bool(true),                      // SPI_GETDRAGFULLWINDOWS
        0x004A => put_bool(true),                      // SPI_GETFONTSMOOTHING
        0x200A => put_u32(2),                          // SPI_GETFONTSMOOTHINGTYPE: ClearType
        0x0046 => put_bool(false),                     // SPI_GETSCREENREADER
        0x0038 => put_bool(false),                     // SPI_GETSHOWSOUNDS
        0x0044 => put_bool(false),                     // SPI_GETKEYBOARDPREF
        0x100A => put_bool(false),                     // SPI_GETKEYBOARDCUES (Unterstriche erst mit Alt)
        0x1002 => put_bool(true),                      // SPI_GETMENUANIMATION
        0x1004 => put_bool(true),                      // SPI_GETCOMBOBOXANIMATION
        0x1006 => put_bool(true),                      // SPI_GETLISTBOXSMOOTHSCROLLING
        0x1008 => put_bool(true),                      // SPI_GETGRADIENTCAPTIONS
        0x1012 => put_bool(true),                      // SPI_GETMENUFADE
        0x1014 => put_bool(true),                      // SPI_GETSELECTIONFADE
        0x1016 | 0x1018 => put_bool(true),             // SPI_GETTOOLTIPANIMATION/-FADE
        0x101A => put_bool(true),                      // SPI_GETCURSORSHADOW
        0x101C | 0x101E | 0x1020 => put_bool(false),   // SPI_GETMOUSESONAR/-CLICKLOCK/-VANISH
        0x100C | 0x100E => put_bool(action == 0x100E), // SPI_GETACTIVEWNDTRKZORDER, SPI_GETHOTTRACKING
        0x1022 => put_bool(true),                      // SPI_GETFLATMENU
        0x1024 => put_bool(true),                      // SPI_GETDROPSHADOW
        0x103E => put_bool(true),                      // SPI_GETUIEFFECTS
        0x1042 => put_bool(true),                      // SPI_GETCLIENTAREAANIMATION
        0x1048 => put_bool(false),                     // SPI_GETDISABLEOVERLAPPEDCONTENT
        0x2006 => put_u32(1),                          // SPI_GETCARETWIDTH
        0x200E | 0x2010 => put_u32(1),                 // SPI_GETFOCUSBORDERWIDTH/HEIGHT
        0x2016 => put_u32(5000),                       // SPI_GETMESSAGEDURATION
        0x201C => put_u32(2),                          // SPI_GETMOUSEWHEELROUTING: an das Fenster unter dem Zeiger
        0x2000 => put_u32(200_000),                    // SPI_GETFOREGROUNDLOCKTIMEOUT
        0x2004 => put_u32(3),                          // SPI_GETFOREGROUNDFLASHCOUNT
        0x2008 => put_u32(1200),                       // SPI_GETMOUSECLICKLOCKTIME
        0x200C => put_u32(1400),                       // SPI_GETFONTSMOOTHINGCONTRAST
        0x2012 => put_u32(1),                          // SPI_GETFONTSMOOTHINGORIENTATION: RGB
        0x0010 => put_bool(false),                     // SPI_GETSCREENSAVEACTIVE
        0x000E => put_u32(900),                        // SPI_GETSCREENSAVETIMEOUT
        0x005B => put_bool(false),                     // SPI_GETSNAPTODEFBUTTON
        0x0070 => put_u32(10),                         // SPI_GETMOUSESPEED
        0x001B => put_bool(true),                      // SPI_GETMENUDROPALIGNMENT
        _ => {
            // Unbekannte Abfragen und alle SPI_SET… (Windows-Programme ändern die Sitzung nicht)
            eprintln!("nocta-pe: SystemParametersInfo-Aktion {action:#x} (uParam {uparam}) wird nicht unterstützt");
            teb::set_last_error(ERROR_ACCESS_DENIED);
            return FALSE;
        }
    }
    TRUE
}

unsafe extern "win64" fn SystemParametersInfoA(action: u32, uparam: u32, pv: *mut u8, ini: u32) -> Bool {
    match action {
        // Strukturen mit LOGFONTA: nur Schriftnamen umwandeln
        0x0029 | 0x001F => {
            let mut w = [0u8; 504];
            let size = if action == 0x29 { std::ptr::read_unaligned(pv as *const u32) } else { 0 };
            if action == 0x29 {
                std::ptr::write_unaligned(w.as_mut_ptr() as *mut u32, if size == 344 { 504 } else { 500 });
            }
            if SystemParametersInfoW(action, uparam, w.as_mut_ptr(), ini) == FALSE {
                return FALSE;
            }
            let conv = |src: *const u8, dst: *mut u8| {
                std::ptr::copy_nonoverlapping(src, dst, 28);
                std::ptr::copy_nonoverlapping(c"Segoe UI".as_ptr() as *const u8, dst.add(28), 9);
            };
            if action == 0x1F {
                conv(w.as_ptr(), pv);
            } else {
                // NONCLIENTMETRICSA: LOGFONTA ist 60 Byte statt 92
                std::ptr::copy_nonoverlapping(w.as_ptr().add(4), pv.add(4), 20);
                conv(w.as_ptr().add(24), pv.add(24));
                std::ptr::copy_nonoverlapping(w.as_ptr().add(116), pv.add(84), 8);
                conv(w.as_ptr().add(124), pv.add(92));
                std::ptr::copy_nonoverlapping(w.as_ptr().add(216), pv.add(152), 8);
                conv(w.as_ptr().add(224), pv.add(160));
                conv(w.as_ptr().add(316), pv.add(220));
                conv(w.as_ptr().add(408), pv.add(280));
                if size == 344 {
                    std::ptr::write_unaligned(pv.add(340) as *mut i32, 0);
                }
            }
            TRUE
        }
        _ => SystemParametersInfoW(action, uparam, pv, ini),
    }
}

// ---- Bildschirme (Monitore) ------------------------------------------------------------------

/// HMONITOR des ersten Bildschirms; die übrigen folgen fortlaufend
const HMONITOR: usize = 0x0001_0001;

unsafe fn put_rect(p: *mut u8, r: [i32; 4]) {
    for (i, v) in r.iter().enumerate() {
        std::ptr::write_unaligned(p.add(4 * i) as *mut i32, *v);
    }
}
fn screen_rects() -> Vec<[i32; 4]> {
    super::display::screens().iter().map(|s| [s.x, s.y, s.x + s.w, s.y + s.h]).collect()
}
/// Bildschirm mit der größten Überdeckung bzw. nach MONITOR_DEFAULTTONULL (0), -PRIMARY (1), -NEAREST (2)
fn monitor_at(r: [i32; 4], flags: u32) -> usize {
    let all = screen_rects();
    let cover = |s: &[i32; 4]| {
        let (w, h) = (r[2].min(s[2]) - r[0].max(s[0]), r[3].min(s[3]) - r[1].max(s[1]));
        if w > 0 && h > 0 {
            w as i64 * h as i64
        } else {
            0
        }
    };
    if let Some((i, _)) = all.iter().enumerate().filter(|(_, s)| cover(s) > 0).max_by_key(|(i, s)| (cover(s), usize::MAX - i)) {
        return HMONITOR + i;
    }
    let gap = |a: i32, b: i32, lo: i32, hi: i32| (lo - b).max(a - hi).max(0) as i64;
    match flags {
        0 => 0,
        2 => {
            let far = |s: &[i32; 4]| gap(r[0], r[2], s[0], s[2]).pow(2) + gap(r[1], r[3], s[1], s[3]).pow(2);
            HMONITOR + (0..all.len()).min_by_key(|&i| far(&all[i])).unwrap_or(0)
        }
        _ => HMONITOR,
    }
}

unsafe extern "win64" fn EnumDisplayMonitors(_hdc: usize, clip: *const i32, proc_: usize, lp: usize) -> Bool {
    if proc_ == 0 {
        return FALSE;
    }
    // RECT für den Rückruf unter 2 GiB (32-Bit-Programme)
    let r = super::heap::malloc(16);
    let mut go = true;
    for (i, s) in screen_rects().into_iter().enumerate() {
        let hit = clip.is_null() || {
            let c = [0, 1, 2, 3].map(|k| clip.add(k).read_unaligned());
            c[0] < s[2] && c[2] > s[0] && c[1] < s[3] && c[3] > s[1]
        };
        if hit && go {
            put_rect(r, s);
            go = wow::call_app(proc_, &[HMONITOR + i, 0, r as usize, lp]) as u32 != 0;
        }
    }
    super::heap::free(r);
    go as Bool
}
/// Wayland verrät nicht, wo ein Fenster liegt; gemeldet wird der Hauptbildschirm
extern "win64" fn MonitorFromWindow(_hwnd: usize, _flags: u32) -> usize {
    HMONITOR
}
extern "win64" fn MonitorFromPoint(pt: u64, flags: u32) -> usize {
    let (x, y) = (pt as u32 as i32, (pt >> 32) as u32 as i32);
    monitor_at([x, y, x.saturating_add(1), y.saturating_add(1)], flags)
}
unsafe extern "win64" fn MonitorFromRect(r: *const i32, flags: u32) -> usize {
    if r.is_null() {
        return HMONITOR;
    }
    monitor_at([0, 1, 2, 3].map(|k| r.add(k).read_unaligned()), flags)
}
/// Platz für ein Fenster der Größe `size` am Punkt `at`: ganz auf dem Bildschirm und, wenn es geht, neben `avoid`
fn popup_place(at: [i32; 2], size: [i32; 2], flags: u32, avoid: Option<[i32; 4]>, screen: [i32; 4]) -> [i32; 4] {
    const VERTICAL: u32 = 0x40;
    // TPM_CENTERALIGN, TPM_RIGHTALIGN, TPM_VCENTERALIGN, TPM_BOTTOMALIGN
    let shift = |n: i32, center: u32, far: u32| match flags {
        f if f & center != 0 => n / 2,
        f if f & far != 0 => n,
        _ => 0,
    };
    let fit = |v: i32, axis: usize| v.min(screen[axis + 2] - size[axis]).max(screen[axis]);
    let mut p = [fit(at[0] - shift(size[0], 4, 8), 0), fit(at[1] - shift(size[1], 0x10, 0x20), 1)];
    let Some(a) = avoid else { return [p[0], p[1], p[0] + size[0], p[1] + size[1]] };
    let hits = |p: [i32; 2]| p[0] < a[2] && p[0] + size[0] > a[0] && p[1] < a[3] && p[1] + size[1] > a[1];
    if hits(p) {
        // TPM_VERTICAL: zuerst über oder unter das Rechteck, sonst zuerst links oder rechts daneben
        let axes = if flags & VERTICAL != 0 { [1, 0] } else { [0, 1] };
        for axis in axes {
            let (before, after) = (a[axis] - size[axis], a[axis + 2]);
            let first = if p[axis] - before < after - p[axis] { [before, after] } else { [after, before] };
            if let Some(v) = first.into_iter().find(|v| fit(*v, axis) == *v) {
                p[axis] = v;
                break;
            }
        }
    }
    [p[0], p[1], p[0] + size[0], p[1] + size[1]]
}
unsafe extern "win64" fn CalculatePopupWindowPosition(
    at: *const i32,
    size: *const i32,
    flags: u32,
    avoid: *const i32,
    out: *mut u8,
) -> Bool {
    if at.is_null() || size.is_null() || out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let two = |p: *const i32| [p.read_unaligned(), p.add(1).read_unaligned()];
    let (at, size) = (two(at), two(size));
    let avoid = (!avoid.is_null()).then(|| [0, 1, 2, 3].map(|k| avoid.add(k).read_unaligned()));
    let i = monitor_at([at[0], at[1], at[0].saturating_add(1), at[1].saturating_add(1)], 2) - HMONITOR;
    let Some(screen) = screen_rects().get(i).copied() else { return FALSE };
    put_rect(out, popup_place(at, size, flags, avoid, screen));
    TRUE
}
/// MONITORINFO (40 Byte) bzw. MONITORINFOEXW (104 Byte, mit Gerätename)
unsafe fn monitor_info(h: usize, mi: *mut u8, wide: bool) -> Bool {
    let i = h.wrapping_sub(HMONITOR);
    let Some(rect) = screen_rects().get(i).copied().filter(|_| !mi.is_null()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    let size = std::ptr::read_unaligned(mi as *const u32);
    let ex = if wide { 104 } else { 72 };
    if size != 40 && size != ex {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    put_rect(mi.add(4), rect);
    put_rect(mi.add(20), rect);
    std::ptr::write_unaligned(mi.add(36) as *mut u32, (i == 0) as u32); // MONITORINFOF_PRIMARY
    if size == ex {
        let name = super::display::device_name(i);
        if wide {
            super::fs::put_w(&name, mi.add(40) as *mut u16, 32);
        } else {
            super::fs::put_a(&name, mi.add(40), 32);
        }
    }
    TRUE
}
unsafe extern "win64" fn GetMonitorInfoW(h: usize, mi: *mut u8) -> Bool {
    monitor_info(h, mi, true)
}
unsafe extern "win64" fn GetMonitorInfoA(h: usize, mi: *mut u8) -> Bool {
    monitor_info(h, mi, false)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CalculatePopupWindowPosition,
        SystemParametersInfoW,
        SystemParametersInfoA,
        EnumDisplayMonitors,
        MonitorFromWindow,
        MonitorFromPoint,
        MonitorFromRect,
        GetMonitorInfoW,
        GetMonitorInfoA,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popups_stay_on_screen_and_beside_their_owner() {
        let place = |at, flags, avoid| popup_place(at, [100, 50], flags, avoid, [0, 0, 1000, 500]);
        assert_eq!(place([10, 10], 0, None), [10, 10, 110, 60]);
        assert_eq!(place([200, 100], 4 | 0x20, None), [150, 50, 250, 100]);
        assert_eq!(place([990, 490], 0, None), [900, 450, 1000, 500]);
        // Schaltfläche am unteren Rand: Das Fenster klappt nach oben auf
        let button = [300, 460, 400, 480];
        assert_eq!(place([300, 480], 0x40, Some(button)), [300, 410, 400, 460]);
        // Links und rechts gleich weit: wie bei Menüs nach rechts; ohne Platz dort nach links
        assert_eq!(place([300, 480], 0, Some(button)), [400, 450, 500, 500]);
        assert_eq!(place([850, 480], 0, Some([850, 460, 950, 480])), [750, 450, 850, 500]);
        // Größer als der Bildschirm: links oben beginnen
        assert_eq!(popup_place([5, 5], [2000, 50], 0, None, [0, 0, 1000, 500])[0], 0);
    }
}
