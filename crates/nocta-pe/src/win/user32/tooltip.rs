//! Quickinfo-Steuerelement `tooltips_class32` (comctl32), Verwaltungsteil.
//!
//! Quellen: Microsoft-Dokumentation „Tooltip Control Reference“ (TTM_*, TTTOOLINFO, TTF_*).
//! Umgesetzt: Werkzeuge anlegen, ändern, löschen, aufzählen, abfragen (A/W), Treffertest,
//! Texte (auch LPSTR_TEXTCALLBACK wird gespeichert), Verzögerungen, Farben, Ränder, maximale
//! Breite, Aktiv-Schalter, Titel.
//! Noch nicht umgesetzt (KI-PE-025): das Einblenden der Quickinfo selbst – unter Wayland bräuchte
//! es ein Popup ohne Eingabe-Grab, das nocta-pe noch nicht anlegt. Die Verwaltung ist echt, damit
//! Programme, die Quickinfos anlegen und abfragen, normal weiterlaufen; angezeigt wird nichts.

use super::*;

pub const TOOLTIP_ATOM: u16 = 0xC104;

const LPSTR_TEXTCALLBACK: usize = usize::MAX;
const TTF_IDISHWND: u32 = 0x0001;

#[derive(Clone, Default)]
struct Tool {
    flags: u32,
    hwnd: usize,
    id: usize,
    rect: [i32; 4],
    hinst: usize,
    /// None = LPSTR_TEXTCALLBACK; Some(Err(id)) = Zeichenkettenressource
    text: Option<Result<String, usize>>,
    param: isize,
}

#[derive(Clone)]
struct Tips {
    tools: Vec<Tool>,
    active: bool,
    delays: [i32; 3],
    colors: (u32, u32),
    margin: [i32; 4],
    max_width: i32,
    title: (usize, String),
}

impl Default for Tips {
    fn default() -> Self {
        Tips {
            tools: Vec::new(),
            active: true,
            delays: [500, 5000, 100], // TTDT_INITIAL, TTDT_AUTOPOP, TTDT_RESHOW (Doku-Standardwerte)
            colors: (0x00E1FFFF, 0),
            margin: [0; 4],
            max_width: -1,
            title: (0, String::new()),
        }
    }
}

static TIPS: Mutex<Option<HashMap<usize, Tips>>> = Mutex::new(None);

fn tips<R>(hwnd: usize, f: impl FnOnce(&mut Tips) -> R) -> R {
    let mut g = TIPS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

fn ptr_off() -> (usize, usize, usize, usize, usize, usize, usize) {
    // (hwnd, uId, rect, hinst, lpszText, lParam, Mindestgröße für lParam)
    if crate::wow::active() {
        (8, 12, 16, 32, 36, 40, 44)
    } else {
        (8, 16, 24, 40, 48, 56, 64)
    }
}

/// TTTOOLINFO lesen. Die Struktur kommt immer in der Form des Programms (32-Bit-Programme
/// schicken sie ohne Umsetzung, siehe wow32.rs), daher die Versätze aus `ptr_off`.
unsafe fn read_tool(p: *const u8, wide: bool) -> Option<Tool> {
    if p.is_null() {
        return None;
    }
    let (oh, oi, or, ohi, ot, ol, min_l) = ptr_off();
    let cb = (p as *const u32).read_unaligned() as usize;
    let gp = |o: usize| crate::wow::get_ptr(p.add(o));
    let mut rect = [0i32; 4];
    std::ptr::copy_nonoverlapping(p.add(or) as *const i32, rect.as_mut_ptr(), 4);
    let raw = gp(ot);
    let raw = if crate::wow::active() && raw == 0xFFFF_FFFF || raw as isize == -1 { LPSTR_TEXTCALLBACK } else { raw };
    let hinst = gp(ohi);
    let text = if raw == LPSTR_TEXTCALLBACK {
        None
    } else if raw != 0 && raw < 0x10000 && hinst != 0 {
        Some(Err(raw))
    } else if raw == 0 {
        Some(Ok(String::new()))
    } else {
        Some(Ok(
            if wide { super::super::fs::str_w(raw as *const u16) } else { super::super::fs::str_a(raw as *const u8) }.unwrap_or_default()
        ))
    };
    Some(Tool {
        flags: (p.add(4) as *const u32).read_unaligned(),
        hwnd: gp(oh),
        id: gp(oi),
        rect,
        hinst,
        text,
        param: if cb >= min_l { gp(ol) as isize } else { 0 },
    })
}

/// Werkzeug in die TTTOOLINFO des Programms schreiben (ohne Text; siehe `write_text`)
unsafe fn write_tool(p: *mut u8, t: &Tool) {
    let (oh, oi, or, ohi, ot, ol, min_l) = ptr_off();
    let cb = (p as *const u32).read_unaligned() as usize;
    (p.add(4) as *mut u32).write_unaligned(t.flags);
    crate::wow::put_ptr(p.add(oh), t.hwnd);
    crate::wow::put_ptr(p.add(oi), t.id);
    std::ptr::copy_nonoverlapping(t.rect.as_ptr(), p.add(or) as *mut i32, 4);
    crate::wow::put_ptr(p.add(ohi), t.hinst);
    if t.text.is_none() {
        crate::wow::put_ptr(p.add(ot), if crate::wow::active() { 0xFFFF_FFFF } else { LPSTR_TEXTCALLBACK });
    }
    if cb >= min_l {
        crate::wow::put_ptr(p.add(ol), t.param as usize);
    }
}

/// Text in den lpszText-Puffer des Programms (Doku: mindestens 80 Zeichen)
unsafe fn write_text(p: *mut u8, t: &Tool, wide: bool) {
    let (.., ot, _, _) = ptr_off();
    let buf = crate::wow::get_ptr(p.add(ot));
    let s = match &t.text {
        Some(Ok(s)) => s.clone(),
        _ => String::new(),
    };
    if buf == 0 || buf == LPSTR_TEXTCALLBACK {
        return;
    }
    if wide {
        let w: Vec<u16> = s.encode_utf16().take(79).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
        *(buf as *mut u16).add(w.len()) = 0;
    } else {
        let b = &s.as_bytes()[..s.len().min(79)];
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, b.len());
        *(buf as *mut u8).add(b.len()) = 0;
    }
}

fn same(a: &Tool, hwnd: usize, id: usize) -> bool {
    a.hwnd == hwnd && a.id == id
}

pub extern "win64" fn tooltip_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_CREATE {
        tips(hwnd, |_| ());
        return 0;
    }
    if msg == WM_NCDESTROY {
        if let Some(m) = TIPS.lock().unwrap().as_mut() {
            m.remove(&hwnd);
        }
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        return r;
    }
    let p = lp as *mut u8;
    // SAFETY: Zeiger-lParams der TTM_*-Nachrichten zeigen laut Doku auf TTTOOLINFO/TTHITTESTINFO
    unsafe {
        match msg {
            0x0401 => {
                tips(hwnd, |t| t.active = wp != 0); // TTM_ACTIVATE
                0
            }
            0x0403 => {
                // TTM_SETDELAYTIME: TTDT_AUTOMATIC (0) setzt alle aus der Anfangszeit
                let v = (lp & 0xFFFF) as i16 as i32;
                tips(hwnd, |t| match wp {
                    0 => {
                        let v = if v < 0 { 500 } else { v };
                        t.delays = [v, v * 10, v / 5];
                    }
                    1 => t.delays[2] = v, // TTDT_RESHOW
                    2 => t.delays[1] = v, // TTDT_AUTOPOP
                    3 => t.delays[0] = v, // TTDT_INITIAL
                    _ => {}
                });
                0
            }
            0x0404 | 0x0432 => {
                // TTM_ADDTOOLA/W
                let Some(tool) = read_tool(p, msg == 0x0432) else { return 0 };
                tips(hwnd, |t| {
                    t.tools.retain(|x| !same(x, tool.hwnd, tool.id));
                    t.tools.push(tool);
                });
                1
            }
            0x0405 | 0x0433 => {
                // TTM_DELTOOLA/W
                if let Some(tool) = read_tool(p, msg == 0x0433) {
                    tips(hwnd, |t| t.tools.retain(|x| !same(x, tool.hwnd, tool.id)));
                }
                0
            }
            0x0406 | 0x0434 => {
                // TTM_NEWTOOLRECTA/W
                if let Some(tool) = read_tool(p, msg == 0x0434) {
                    tips(hwnd, |t| {
                        if let Some(x) = t.tools.iter_mut().find(|x| same(x, tool.hwnd, tool.id)) {
                            x.rect = tool.rect;
                        }
                    });
                }
                0
            }
            0x0407 => 0, // TTM_RELAYEVENT: ohne Anzeige nichts zu tun (KI-PE-025)
            0x0408 | 0x0435 => {
                // TTM_GETTOOLINFOA/W
                let Some(q) = read_tool(p, msg == 0x0435) else { return 0 };
                let Some(tool) = tips(hwnd, |t| t.tools.iter().find(|x| same(x, q.hwnd, q.id)).cloned()) else { return 0 };
                write_tool(p, &tool);
                write_text(p, &tool, msg == 0x0435);
                1
            }
            0x0409 | 0x0436 => {
                // TTM_SETTOOLINFOA/W
                if let Some(tool) = read_tool(p, msg == 0x0436) {
                    tips(hwnd, |t| {
                        if let Some(x) = t.tools.iter_mut().find(|x| same(x, tool.hwnd, tool.id)) {
                            *x = tool;
                        }
                    });
                }
                0
            }
            0x040A | 0x0437 => {
                // TTM_HITTESTA/W: TTHITTESTINFO {hwnd, POINT pt, TTTOOLINFO ti}
                if p.is_null() {
                    return 0;
                }
                let ps = crate::wow::ptr_size();
                let w = crate::wow::get_ptr(p);
                let (x, y) = ((p.add(ps) as *const i32).read_unaligned(), (p.add(ps + 4) as *const i32).read_unaligned());
                let ti = p.add(ps + 8);
                let found = tips(hwnd, |t| {
                    t.tools
                        .iter()
                        .find(|tl| {
                            tl.hwnd == w
                                && (tl.flags & TTF_IDISHWND != 0
                                    || (x >= tl.rect[0] && x < tl.rect[2] && y >= tl.rect[1] && y < tl.rect[3]))
                        })
                        .cloned()
                });
                match found {
                    Some(tool) => {
                        // TTTOOLINFO mit lParam und lpReserved (Größe der Form des Programms)
                        (ti as *mut u32).write_unaligned(if ps == 8 { 72 } else { 48 });
                        write_tool(ti, &tool);
                        1
                    }
                    None => 0,
                }
            }
            0x040B | 0x0438 => {
                // TTM_GETTEXTA/W: Text des Werkzeugs aus ti in ti.lpszText
                let Some(q) = read_tool(p, msg == 0x0438) else { return 0 };
                if let Some(tool) = tips(hwnd, |t| t.tools.iter().find(|x| same(x, q.hwnd, q.id)).cloned()) {
                    write_text(p, &tool, msg == 0x0438);
                }
                0
            }
            0x040C | 0x0439 => {
                // TTM_UPDATETIPTEXTA/W
                if let Some(tool) = read_tool(p, msg == 0x0439) {
                    tips(hwnd, |t| {
                        if let Some(x) = t.tools.iter_mut().find(|x| same(x, tool.hwnd, tool.id)) {
                            x.text = tool.text;
                            x.hinst = tool.hinst;
                        }
                    });
                }
                0
            }
            0x040D => tips(hwnd, |t| t.tools.len() as isize), // TTM_GETTOOLCOUNT
            0x040E | 0x043A => {
                // TTM_ENUMTOOLSA/W
                let Some(tool) = tips(hwnd, |t| t.tools.get(wp).cloned()) else { return 0 };
                if !p.is_null() {
                    write_tool(p, &tool);
                    write_text(p, &tool, msg == 0x043A);
                }
                1
            }
            0x040F | 0x043B => 0, // TTM_GETCURRENTTOOLA/W: nie eine Quickinfo sichtbar
            0x0410 => 0,          // TTM_WINDOWFROMPOINT (Standard: WindowFromPoint) – nicht gebraucht
            0x0411 | 0x0412 => 0, // TTM_TRACKACTIVATE/-POSITION: Anzeige fehlt (KI-PE-025)
            0x0413 => {
                tips(hwnd, |t| t.colors.0 = wp as u32); // TTM_SETTIPBKCOLOR
                0
            }
            0x0414 => {
                tips(hwnd, |t| t.colors.1 = wp as u32); // TTM_SETTIPTEXTCOLOR
                0
            }
            0x0415 => tips(hwnd, |t| match wp {
                // TTM_GETDELAYTIME
                1 => t.delays[2],
                2 => t.delays[1],
                _ => t.delays[0],
            }) as isize,
            0x0416 => tips(hwnd, |t| t.colors.0) as isize, // TTM_GETTIPBKCOLOR
            0x0417 => tips(hwnd, |t| t.colors.1) as isize, // TTM_GETTIPTEXTCOLOR
            0x0418 => tips(hwnd, |t| std::mem::replace(&mut t.max_width, lp as i32)) as isize, // TTM_SETMAXTIPWIDTH
            0x0419 => tips(hwnd, |t| t.max_width) as isize, // TTM_GETMAXTIPWIDTH
            0x041A => {
                // TTM_SETMARGIN
                if !p.is_null() {
                    let mut m = [0i32; 4];
                    std::ptr::copy_nonoverlapping(p as *const i32, m.as_mut_ptr(), 4);
                    tips(hwnd, |t| t.margin = m);
                }
                0
            }
            0x041B => {
                // TTM_GETMARGIN
                if !p.is_null() {
                    let m = tips(hwnd, |t| t.margin);
                    std::ptr::copy_nonoverlapping(m.as_ptr(), p as *mut i32, 4);
                }
                0
            }
            0x041C | 0x041D | 0x0422 => 0, // TTM_POP, TTM_UPDATE, TTM_POPUP: nichts sichtbar
            0x0420 | 0x0421 => {
                // TTM_SETTITLEA/W(Symbol, Titel)
                let s = if lp == 0 {
                    String::new()
                } else if msg == 0x0421 {
                    super::super::fs::str_w(p as *const u16).unwrap_or_default()
                } else {
                    super::super::fs::str_a(p as *const u8).unwrap_or_default()
                };
                tips(hwnd, |t| t.title = (wp, s));
                1
            }
            WM_PAINT => {
                let mut ps = [0usize; 9];
                BeginPaint(hwnd, ps.as_mut_ptr() as *mut u8);
                EndPaint(hwnd, ps.as_ptr() as *const u8);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
