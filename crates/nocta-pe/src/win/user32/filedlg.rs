//! comdlg32: Datei-öffnen- und Speichern-Dialog (GetOpenFileName/GetSaveFileName A/W),
//! CommDlgExtendedError, GetFileTitle. Verhalten nach der Microsoft-Doku zu OPENFILENAME.
//!
//! Der Dialog ist ein eigener, aus einer Vorlage erzeugter Dialog mit den eingebauten
//! Steuerelementen: Ordneranzeige, Liste (Ordner mit „\\“ am Ende, „..“ für den übergeordneten),
//! Dateiname und Dateityp. Eingabe eines Ordnernamens wechselt hinein, Platzhalter („*.txt“)
//! filtern. Hook-Prozeduren und eigene Vorlagen (OFN_ENABLEHOOK/OFN_ENABLETEMPLATE) werden nicht
//! aufgerufen; das wird gemeldet (KI-PE-018).

use super::controls::{message_box, IDCANCEL, IDOK};
use super::*;
use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};

const OFN_OVERWRITEPROMPT: u32 = 0x2;
const OFN_ENABLEHOOK: u32 = 0x20;
const OFN_ENABLETEMPLATE: u32 = 0x40;
const OFN_ENABLETEMPLATEHANDLE: u32 = 0x80;
const OFN_ALLOWMULTISELECT: u32 = 0x200;
const OFN_PATHMUSTEXIST: u32 = 0x800;
const OFN_FILEMUSTEXIST: u32 = 0x1000;
const OFN_CREATEPROMPT: u32 = 0x2000;
const OFN_NOVALIDATE: u32 = 0x100;

const CDERR_STRUCTSIZE: u32 = 0x0001;
const CDERR_INITIALIZATION: u32 = 0x0002;
const FNERR_INVALIDFILENAME: u32 = 0x3002;
const FNERR_BUFFERTOOSMALL: u32 = 0x3003;

static LAST_ERROR: AtomicU32 = AtomicU32::new(0);

const ID_LIST: usize = 0x460;
const ID_NAME: usize = 0x480;
const ID_TYPE: usize = 0x470;
const ID_DIR: usize = 0x441;

const WM_GETTEXT: u32 = 0x000D;
const WM_SETTEXT: u32 = 0x000C;
const WM_INITDIALOG: u32 = 0x0110;
const LB_ADDSTRING: u32 = 0x0180;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_GETCURSEL: u32 = 0x0188;
const CB_ADDSTRING: u32 = 0x0143;
const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;

// ---- OPENFILENAME lesen/schreiben -----------------------------------------------------------------

/// Feldversätze für 64 bzw. 32 Bit
struct Off {
    filter: usize,
    filter_index: usize,
    file: usize,
    max_file: usize,
    file_title: usize,
    max_file_title: usize,
    initial_dir: usize,
    title: usize,
    flags: usize,
    file_offset: usize,
    def_ext: usize,
}
fn off() -> (Off, u32) {
    if wow::ptr_size() == 4 {
        let o = Off {
            filter: 12,
            filter_index: 24,
            file: 28,
            max_file: 32,
            file_title: 36,
            max_file_title: 40,
            initial_dir: 44,
            title: 48,
            flags: 52,
            file_offset: 56,
            def_ext: 60,
        };
        (o, 76) // OPENFILENAME_NT4 (ohne pvReserved …)
    } else {
        let o = Off {
            filter: 24,
            filter_index: 44,
            file: 48,
            max_file: 56,
            file_title: 64,
            max_file_title: 72,
            initial_dir: 80,
            title: 88,
            flags: 96,
            file_offset: 100,
            def_ext: 104,
        };
        (o, 136)
    }
}

/// Zeichenketten einer Breite (A = UTF-8, wie die übrigen A-Funktionen, oder W)
pub(super) unsafe fn read_str(p: usize, wide: bool) -> Option<String> {
    if p == 0 {
        return None;
    }
    if wide {
        super::super::fs::str_w(p as *const u16)
    } else {
        super::super::fs::str_a(p as *const u8)
    }
}
/// Doppelt nullterminierte Liste („Text\0Muster\0…\0\0“)
unsafe fn read_multi(p: usize, wide: bool) -> Vec<String> {
    let mut v = Vec::new();
    if p == 0 {
        return v;
    }
    let unit = if wide { 2 } else { 1 };
    let mut q = p;
    loop {
        let s = read_str(q, wide).unwrap_or_default();
        if s.is_empty() {
            return v;
        }
        let n = if wide { s.encode_utf16().count() } else { s.len() };
        q += (n + 1) * unit;
        v.push(s);
    }
}
/// Schreibt mit Null; Err(benötigte Zeichen), wenn es nicht passt
pub(super) unsafe fn write_str(p: usize, max: usize, s: &str, wide: bool) -> Result<(), usize> {
    if wide {
        let w: Vec<u16> = s.encode_utf16().collect();
        if w.len() + 1 > max {
            return Err(w.len() + 1);
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), p as *mut u16, w.len());
        *(p as *mut u16).add(w.len()) = 0;
    } else {
        let b = s.as_bytes();
        if b.len() + 1 > max {
            return Err(b.len() + 1);
        }
        std::ptr::copy_nonoverlapping(b.as_ptr(), p as *mut u8, b.len());
        *(p as *mut u8).add(b.len()) = 0;
    }
    Ok(())
}
fn units(s: &str, wide: bool) -> usize {
    if wide {
        s.encode_utf16().count()
    } else {
        s.len()
    }
}

// ---- Zustand des Dialogs -----------------------------------------------------------------------------

#[derive(Clone)]
struct Entry {
    name: String,
    dir: bool,
}

struct State {
    save: bool,
    flags: u32,
    dir: String,
    /// (Beschriftung, Muster durch „;“ getrennt)
    filters: Vec<(String, String)>,
    filter: usize,
    /// Eigenes Muster aus dem Namensfeld („*.log“), sonst None
    typed: Option<String>,
    def_ext: Option<String>,
    entries: Vec<Entry>,
    initial_name: String,
    result: Option<String>,
    events: Option<Events>,
}

/// Ereignisse für die COM-Schnittstelle IFileDialog (filedlgcom.rs)
pub(super) enum Event<'a> {
    /// Dialogfenster ist angelegt
    Init(usize),
    /// In einen anderen Ordner gewechselt
    Folder(&'a str),
    /// Anderer Dateityp gewählt (Index ab 0)
    Type(usize),
    /// Benutzer hat bestätigt (voller Pfad, Typ-Index ab 0); false = Dialog bleibt offen
    Ok(&'a str, usize),
}
pub(super) type Events = Box<dyn Fn(Event) -> bool>;

/// Ereignis melden; ohne Empfänger true. Der Empfänger läuft ohne Sperre (er darf den Dialog
/// über die Zugriffsfunktionen unten abfragen).
fn fire(dlg: usize, ev: Event) -> bool {
    let e = with_state(dlg, |s| s.events.take()).flatten();
    let r = e.as_ref().is_none_or(|f| f(ev));
    if let Some(e) = e {
        with_state(dlg, |s| s.events = Some(e));
    }
    r
}

/// Aktueller Ordner eines offenen Dialogs
pub(super) fn dialog_dir(dlg: usize) -> Option<String> {
    with_state(dlg, |s| s.dir.clone())
}
/// Ordner eines offenen Dialogs wechseln
pub(super) fn set_dialog_dir(dlg: usize, dir: &str) {
    if with_state(dlg, |s| s.dir = dir.to_string()).is_some() {
        refresh(dlg);
    }
}
/// Inhalt des Namensfelds eines offenen Dialogs
pub(super) fn dialog_name(dlg: usize) -> String {
    get_text(GetDlgItem(dlg, ID_NAME as i32))
}
pub(super) fn set_dialog_name(dlg: usize, name: &str) {
    set_text(GetDlgItem(dlg, ID_NAME as i32), name);
}

/// Offene Dialoge: (Dialogfenster, Zeiger auf den State in run_dialog)
static STATES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

fn with_state<R>(dlg: usize, f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let v = STATES.lock().unwrap();
    let p = v.iter().find(|e| e.0 == dlg)?.1;
    // SAFETY: Der State lebt in run_dialog, bis der modale Dialog beendet ist; Zugriff nur unter der Sperre
    Some(f(unsafe { &mut *(p as *mut State) }))
}

pub(super) fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    }
}
pub(super) fn parent(dir: &str) -> String {
    let t = dir.trim_end_matches('\\');
    match t.rfind('\\') {
        Some(i) if i <= 2 => t[..=i].to_string(), // „C:\“
        Some(i) => t[..i].to_string(),
        None => dir.to_string(),
    }
}
pub(super) fn is_absolute(p: &str) -> bool {
    p.len() >= 3 && p.as_bytes()[1] == b':' && (p.as_bytes()[2] == b'\\' || p.as_bytes()[2] == b'/')
}

fn patterns(s: &State) -> Vec<String> {
    let raw = s.typed.clone().or_else(|| s.filters.get(s.filter).map(|f| f.1.clone())).unwrap_or_else(|| "*.*".into());
    raw.split(';').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// Inhalt des aktuellen Ordners: „..“, Ordner, passende Dateien (je ohne Beachtung der Schreibweise sortiert)
fn list_dir(s: &State) -> Vec<Entry> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let pats = patterns(s);
    if let Ok(p) = super::super::paths::to_unix(&s.dir) {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if e.path().is_dir() {
                    dirs.push(Entry { name, dir: true });
                } else if pats.iter().any(|p| super::super::paths::wildcard_match(p, &name)) {
                    files.push(Entry { name, dir: false });
                }
            }
        }
    }
    dirs.sort_by_key(|e| e.name.to_lowercase());
    files.sort_by_key(|e| e.name.to_lowercase());
    let mut v = Vec::new();
    if s.dir.trim_end_matches('\\').len() > 2 {
        v.push(Entry { name: "..".into(), dir: true });
    }
    v.extend(dirs);
    v.extend(files);
    v
}

pub(super) fn set_text(h: usize, s: &str) {
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    controls::with_charset(true, || send(h, WM_SETTEXT, 0, w.as_ptr() as isize));
}
pub(super) fn get_text(h: usize) -> String {
    let mut buf = vec![0u16; 1024];
    let n = controls::with_charset(true, || send(h, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize)).max(0) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// Ordneranzeige und Liste neu füllen
fn refresh(dlg: usize) {
    let Some((dir, entries)) = with_state(dlg, |s| {
        s.entries = list_dir(s);
        (s.dir.clone(), s.entries.clone())
    }) else {
        return;
    };
    set_text(GetDlgItem(dlg, ID_DIR as i32), &dir);
    let list = GetDlgItem(dlg, ID_LIST as i32);
    send(list, LB_RESETCONTENT, 0, 0);
    for e in entries {
        let label = if e.dir && e.name != ".." { format!("{}\\", e.name) } else { e.name };
        let w: Vec<u16> = label.encode_utf16().chain([0]).collect();
        controls::with_charset(true, || send(list, LB_ADDSTRING, 0, w.as_ptr() as isize));
    }
}

enum Step {
    Stay,
    Done,
}

/// Eingabe des Namensfelds (oder ein Listeneintrag) übernehmen
fn accept(dlg: usize, text: &str) -> Step {
    let text = text.trim().trim_matches('"').to_string();
    if text.is_empty() {
        return Step::Stay;
    }
    let Some((dir, flags, save, def_ext)) = with_state(dlg, |s| (s.dir.clone(), s.flags, s.save, s.def_ext.clone())) else {
        return Step::Stay;
    };
    if text.contains('*') || text.contains('?') {
        with_state(dlg, |s| s.typed = Some(text.clone()));
        refresh(dlg);
        return Step::Stay;
    }
    let full = if text == ".." {
        parent(&dir)
    } else if is_absolute(&text) {
        text.clone()
    } else {
        join(&dir, &text)
    };
    let unix = super::super::paths::to_unix(&full).ok();
    if unix.as_ref().is_some_and(|p| p.is_dir()) {
        let dir = with_state(dlg, |s| {
            s.dir = full.trim_end_matches('\\').to_string();
            if s.dir.len() == 2 {
                s.dir.push('\\');
            }
            s.dir.clone()
        });
        set_text(GetDlgItem(dlg, ID_NAME as i32), "");
        refresh(dlg);
        if let Some(d) = dir {
            fire(dlg, Event::Folder(&d));
        }
        return Step::Stay;
    }
    // Standarderweiterung, wenn der Name keine hat
    let file_part = full.rsplit('\\').next().unwrap_or("");
    let mut full = full.clone();
    if !file_part.contains('.') {
        if let Some(e) = def_ext.filter(|e| !e.is_empty()) {
            full = format!("{full}.{}", e.trim_start_matches('.'));
        }
    }
    let unix = super::super::paths::to_unix(&full).ok();
    let exists = unix.as_ref().is_some_and(|p| p.exists());
    let parent_ok = unix.as_ref().and_then(|p| p.parent()).is_some_and(|p| p.is_dir());
    if flags & OFN_NOVALIDATE == 0 {
        if !parent_ok && (flags & OFN_PATHMUSTEXIST != 0 || flags & OFN_FILEMUSTEXIST != 0 || save) {
            message_box(
                dlg,
                nocta_i18n::tf!("{full}\nDer Pfad existiert nicht.", "{full}\nThe path does not exist."),
                Some(nocta_i18n::pick("Datei", "File").into()),
                0x30,
            );
            return Step::Stay;
        }
        if !exists && flags & OFN_FILEMUSTEXIST != 0 {
            message_box(
                dlg,
                nocta_i18n::tf!("{full}\nDie Datei wurde nicht gefunden.", "{full}\nThe file was not found."),
                Some(nocta_i18n::pick("Öffnen", "Open").into()),
                0x30,
            );
            return Step::Stay;
        }
        if !exists
            && flags & OFN_CREATEPROMPT != 0
            && message_box(
                dlg,
                nocta_i18n::tf!("{full}\nDie Datei existiert nicht. Erstellen?", "{full}\nThe file does not exist. Create it?"),
                Some(nocta_i18n::pick("Öffnen", "Open").into()),
                0x34,
            ) != 6
        {
            return Step::Stay;
        }
        if exists
            && save
            && flags & OFN_OVERWRITEPROMPT != 0
            && message_box(
                dlg,
                nocta_i18n::tf!("{full}\nDie Datei existiert bereits. Ersetzen?", "{full}\nThe file already exists. Replace it?"),
                Some(nocta_i18n::pick("Speichern unter", "Save As").into()),
                0x34,
            ) != 6
        {
            return Step::Stay;
        }
    }
    let filter = with_state(dlg, |s| s.filter).unwrap_or(0);
    if !fire(dlg, Event::Ok(&full, filter)) {
        return Step::Stay;
    }
    with_state(dlg, |s| s.result = Some(full));
    Step::Done
}

extern "win64" fn file_dlg_proc(dlg: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_INITDIALOG => {
            // lp: Zeiger auf den State aus run_dialog
            STATES.lock().unwrap().push((dlg, lp as usize));
            let Some((filters, filter, name)) = with_state(dlg, |s| (s.filters.clone(), s.filter, s.initial_name.clone())) else {
                return 0;
            };
            let combo = GetDlgItem(dlg, ID_TYPE as i32);
            for (label, _) in &filters {
                let w: Vec<u16> = label.encode_utf16().chain([0]).collect();
                controls::with_charset(true, || send(combo, CB_ADDSTRING, 0, w.as_ptr() as isize));
            }
            if !filters.is_empty() {
                send(combo, CB_SETCURSEL, filter, 0);
            }
            set_text(GetDlgItem(dlg, ID_NAME as i32), &name);
            refresh(dlg);
            fire(dlg, Event::Init(dlg));
            1
        }
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let code = (wp >> 16) & 0xFFFF;
            match (id, code) {
                (IDOK, _) => {
                    let text = get_text(GetDlgItem(dlg, ID_NAME as i32));
                    if let Step::Done = accept(dlg, &text) {
                        super::dialogs::EndDialog(dlg, IDOK as isize);
                    }
                }
                (IDCANCEL, _) => {
                    super::dialogs::EndDialog(dlg, IDCANCEL as isize);
                }
                (ID_LIST, 1 | 2) => {
                    // LBN_SELCHANGE: Dateiname übernehmen; LBN_DBLCLK: Ordner öffnen bzw. fertig
                    let i = send(GetDlgItem(dlg, ID_LIST as i32), LB_GETCURSEL, 0, 0);
                    let e = with_state(dlg, |s| s.entries.get(i.max(0) as usize).cloned()).flatten();
                    if let (Some(e), true) = (e, i >= 0) {
                        if !e.dir {
                            set_text(GetDlgItem(dlg, ID_NAME as i32), &e.name);
                        }
                        if code == 2 {
                            if let Step::Done = accept(dlg, &e.name) {
                                super::dialogs::EndDialog(dlg, IDOK as isize);
                            }
                        }
                    }
                }
                (ID_TYPE, 1) => {
                    // CBN_SELCHANGE
                    let i = send(GetDlgItem(dlg, ID_TYPE as i32), CB_GETCURSEL, 0, 0);
                    if i >= 0 {
                        with_state(dlg, |s| {
                            s.filter = i as usize;
                            s.typed = None;
                        });
                        refresh(dlg);
                        fire(dlg, Event::Type(i as usize));
                    }
                }
                _ => {}
            }
            1
        }
        _ => 0,
    }
}

// ---- Vorlage -------------------------------------------------------------------------------------

fn template(title: &str, ok: &str) -> Vec<u8> {
    const CHILD: u32 = 0x5000_0000; // WS_CHILD | WS_VISIBLE
    const TAB: u32 = 0x0001_0000;
    const BORDER: u32 = 0x0080_0000;
    const VSCROLL: u32 = 0x0020_0000;
    // (Klasse, Kennung, Stil, x, y, cx, cy, Text) – Reihenfolge = Tab-Reihenfolge
    let items: [Item; 9] = [
        (0x81, ID_NAME, CHILD | TAB | BORDER | 0x80, 60, 126, 140, 12, ""),
        (0x85, ID_TYPE, CHILD | TAB | VSCROLL | 0x3, 60, 144, 140, 80, ""),
        (0x80, IDOK, CHILD | TAB | 0x1, 206, 124, 48, 14, ok),
        (0x80, IDCANCEL, CHILD | TAB, 206, 142, 48, 14, nocta_i18n::pick("Abbrechen", "Cancel")),
        (0x83, ID_LIST, CHILD | TAB | BORDER | VSCROLL | 0x1, 6, 22, 248, 98, ""),
        (0x82, 0xFFFF, CHILD, 6, 7, 40, 10, nocta_i18n::pick("Ordner:", "Folder:")),
        (0x82, ID_DIR, CHILD, 48, 7, 206, 10, ""),
        (0x82, 0xFFFF, CHILD, 6, 128, 52, 10, nocta_i18n::pick("Dateiname:", "File name:")),
        (0x82, 0xFFFF, CHILD, 6, 146, 52, 10, nocta_i18n::pick("Dateityp:", "File type:")),
    ];
    dialog_template(title, 260, 166, &items)
}

/// Steuerelement einer Dialogvorlage: (Klassen-Atom, Kennung, Stil, x, y, cx, cy, Text)
pub(super) type Item<'a> = (u16, usize, u32, i16, i16, i16, i16, &'a str);

/// DLGTEMPLATE im Speicher: modaler, zentrierter Dialog mit Segoe UI 9
pub(super) fn dialog_template(title: &str, cx: i16, cy: i16, items: &[Item]) -> Vec<u8> {
    fn w16(v: &mut Vec<u8>, x: u16) {
        v.extend_from_slice(&x.to_le_bytes());
    }
    fn w32(v: &mut Vec<u8>, x: u32) {
        v.extend_from_slice(&x.to_le_bytes());
    }
    fn wstr(v: &mut Vec<u8>, s: &str) {
        for u in s.encode_utf16() {
            w16(v, u);
        }
        w16(v, 0);
    }
    let mut v = Vec::new();
    // DS_MODALFRAME | DS_SETFONT | DS_CENTER | WS_POPUP | WS_CAPTION | WS_SYSMENU
    w32(&mut v, 0x80 | 0x40 | 0x800 | 0x8000_0000 | 0x00C0_0000 | 0x0008_0000);
    w32(&mut v, 0);
    w16(&mut v, items.len() as u16);
    for x in [0i16, 0, cx, cy] {
        w16(&mut v, x as u16);
    }
    w16(&mut v, 0); // kein Menü
    w16(&mut v, 0); // Standardklasse
    wstr(&mut v, title);
    w16(&mut v, 9);
    wstr(&mut v, "Segoe UI");
    for &(class, id, style, x, y, cx, cy, text) in items {
        while v.len() % 4 != 0 {
            v.push(0);
        }
        w32(&mut v, style);
        w32(&mut v, 0);
        for n in [x, y, cx, cy] {
            w16(&mut v, n as u16);
        }
        w16(&mut v, id as u16);
        w16(&mut v, 0xFFFF);
        w16(&mut v, class);
        wstr(&mut v, text);
        w16(&mut v, 0);
    }
    v
}

// ---- Ablauf --------------------------------------------------------------------------------------

/// Was der Dialog anzeigen soll (aus OPENFILENAME oder IFileDialog)
pub(super) struct Request {
    pub save: bool,
    /// OFN_*-Bits (die gleichnamigen FOS_*-Bits haben dieselben Werte)
    pub flags: u32,
    pub owner: usize,
    pub dir: String,
    pub name: String,
    pub filters: Vec<(String, String)>,
    pub filter: usize,
    pub def_ext: Option<String>,
    pub title: String,
    pub ok_label: Option<String>,
    pub events: Option<Events>,
}

/// Modalen Dialog zeigen. Ok(None) = abgebrochen, Ok(Some((Pfad, Typ-Index ab 0))),
/// Err(CDERR_*) = nicht anzeigbar.
pub(super) fn show(req: Request) -> Result<Option<(String, usize)>, u32> {
    let name = if req.save { "GetSaveFileName" } else { "GetOpenFileName" };
    if req.flags & OFN_ALLOWMULTISELECT != 0 {
        eprintln!("nocta-pe: {name}: Mehrfachauswahl wird nicht unterstützt (eine Datei wählbar)");
    }
    if !ui(super::ensure_wl) {
        eprintln!("nocta-pe: {name} ohne Anzeige (kein Wayland-Compositor)");
        return Err(CDERR_INITIALIZATION);
    }
    let dir = if req.dir.len() == 2 { format!("{}\\", req.dir) } else { req.dir };
    let filter = if req.filter < req.filters.len() { req.filter } else { 0 };
    let tpl = template(
        &req.title,
        req.ok_label.as_deref().unwrap_or(if req.save {
            nocta_i18n::pick("Speichern", "Save")
        } else {
            nocta_i18n::pick("Öffnen", "Open")
        }),
    );
    let mut state = Box::new(State {
        save: req.save,
        flags: req.flags,
        dir,
        filters: req.filters,
        filter,
        typed: None,
        def_ext: req.def_ext,
        entries: Vec::new(),
        initial_name: req.name,
        result: None,
        events: req.events,
    });
    let sp = &mut *state as *mut State as usize;
    // SAFETY: tpl ist eine gültige Dialogvorlage, der State lebt bis nach dem modalen Dialog
    let r = unsafe {
        super::dialogs::DialogBoxIndirectParamW(0, tpl.as_ptr() as usize, req.owner, file_dlg_proc as *const () as usize, sp as isize)
    };
    STATES.lock().unwrap().retain(|e| e.1 != sp);
    if r == -1 {
        return Err(CDERR_INITIALIZATION);
    }
    Ok(state.result.clone().filter(|_| r == IDOK as isize).map(|p| (p, state.filter)))
}

unsafe fn run_dialog(ofn: usize, wide: bool, save: bool) -> i32 {
    LAST_ERROR.store(0, Ordering::Relaxed);
    let (o, min_size) = off();
    if ofn == 0 || *(ofn as *const u32) < min_size {
        LAST_ERROR.store(CDERR_STRUCTSIZE, Ordering::Relaxed);
        return 0;
    }
    let rd32 = |at: usize| *((ofn + at) as *const u32);
    let ptr = |at: usize| wow::get_ptr((ofn + at) as *const u8);
    let owner = ptr(wow::ptr_size());
    let flags = rd32(o.flags);
    let name = if save { "GetSaveFileName" } else { "GetOpenFileName" };
    if flags & (OFN_ENABLEHOOK | OFN_ENABLETEMPLATE | OFN_ENABLETEMPLATEHANDLE) != 0 {
        eprintln!("nocta-pe: {name}: Hook-Prozedur bzw. eigene Vorlage werden nicht unterstützt (Dialog ohne sie)");
    }
    let file_buf = ptr(o.file);
    let max_file = rd32(o.max_file) as usize;
    if file_buf == 0 || max_file == 0 {
        LAST_ERROR.store(FNERR_INVALIDFILENAME, Ordering::Relaxed);
        return 0;
    }
    let initial = read_str(file_buf, wide).unwrap_or_default();
    // Startordner: Pfad im Dateinamen, sonst lpstrInitialDir, sonst aktueller Ordner
    let (mut dir, mut init_name) = (None, initial.clone());
    if let Some(i) = initial.rfind('\\') {
        dir = Some(initial[..i.max(2)].to_string());
        init_name = initial[i + 1..].to_string();
    }
    let dir = dir
        .or_else(|| read_str(ptr(o.initial_dir), wide).filter(|s| !s.is_empty()))
        .unwrap_or_else(super::super::paths::current_dir_windows);
    let list = read_multi(ptr(o.filter), wide);
    let filters: Vec<(String, String)> = list.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].clone(), c[1].clone())).collect();
    let fi = rd32(o.filter_index) as usize;
    let filter = if fi >= 1 && fi <= filters.len() { fi - 1 } else { 0 };
    let title = read_str(ptr(o.title), wide).unwrap_or_else(|| {
        if save {
            nocta_i18n::pick("Speichern unter", "Save As").into()
        } else {
            nocta_i18n::pick("Öffnen", "Open").into()
        }
    });
    let req = Request {
        save,
        flags,
        owner,
        dir,
        name: init_name,
        filters,
        filter,
        def_ext: read_str(ptr(o.def_ext), wide),
        title,
        ok_label: None,
        events: None,
    };
    let (full, filter) = match show(req) {
        Err(e) => {
            LAST_ERROR.store(e, Ordering::Relaxed);
            return 0;
        }
        Ok(None) => return 0,
        Ok(Some(r)) => r,
    };
    if let Err(need) = write_str(file_buf, max_file, &full, wide) {
        // Doku: die ersten zwei Byte enthalten die benötigte Größe in Zeichen
        *(file_buf as *mut u16) = need.min(0xFFFF) as u16;
        LAST_ERROR.store(FNERR_BUFFERTOOSMALL, Ordering::Relaxed);
        return 0;
    }
    let file_start = full.rfind('\\').map_or(0, |i| i + 1);
    let title_part = &full[file_start..];
    let off_units = units(&full[..file_start], wide);
    let ext_units = match title_part.rfind('.') {
        Some(i) => units(&full[..file_start + i + 1], wide),
        None => units(&full, wide), // auf die abschließende Null
    };
    *((ofn + o.file_offset) as *mut u16) = off_units as u16;
    *((ofn + o.file_offset + 2) as *mut u16) = ext_units as u16;
    *((ofn + o.filter_index) as *mut u32) = filter as u32 + 1;
    let ft = ptr(o.file_title);
    if ft != 0 {
        let _ = write_str(ft, rd32(o.max_file_title) as usize, title_part, wide);
    }
    1
}

unsafe extern "win64" fn GetOpenFileNameW(ofn: usize) -> i32 {
    run_dialog(ofn, true, false)
}
unsafe extern "win64" fn GetOpenFileNameA(ofn: usize) -> i32 {
    run_dialog(ofn, false, false)
}
unsafe extern "win64" fn GetSaveFileNameW(ofn: usize) -> i32 {
    run_dialog(ofn, true, true)
}
unsafe extern "win64" fn GetSaveFileNameA(ofn: usize) -> i32 {
    run_dialog(ofn, false, true)
}
/// Die Farbauswahl von Windows fehlt; das ist ein Fehler, kein „Abbrechen“ (KI-PE-072)
extern "win64" fn ChooseColorW(_choice: usize) -> i32 {
    const CDERR_DIALOGFAILURE: u32 = 0xFFFF;
    LAST_ERROR.store(CDERR_DIALOGFAILURE, Ordering::Relaxed);
    0
}
extern "win64" fn CommDlgExtendedError() -> u32 {
    LAST_ERROR.load(Ordering::Relaxed)
}

/// GetFileTitle: Dateiname ohne Pfad; Rückgabe 0, bei zu kleinem Puffer die nötige Größe
unsafe fn file_title(path: usize, buf: usize, max: u16, wide: bool) -> i16 {
    let Some(p) = read_str(path, wide) else { return -1 };
    let t = p.rsplit(['\\', '/', ':']).next().unwrap_or("");
    if t.is_empty() || t.contains(['*', '?']) {
        return -1;
    }
    if buf == 0 || write_str(buf, max as usize, t, wide).is_err() {
        return (units(t, wide) + 1) as i16;
    }
    0
}
unsafe extern "win64" fn GetFileTitleW(path: usize, buf: usize, max: u16) -> i16 {
    file_title(path, buf, max, true)
}
unsafe extern "win64" fn GetFileTitleA(path: usize, buf: usize, max: u16) -> i16 {
    file_title(path, buf, max, false)
}

pub fn comdlg32_exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        ChooseColorW,
        GetOpenFileNameW,
        GetOpenFileNameA,
        GetSaveFileNameW,
        GetSaveFileNameA,
        CommDlgExtendedError,
        GetFileTitleW,
        GetFileTitleA
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pfade_und_vorlage() {
        assert_eq!(parent("C:\\a\\b"), "C:\\a");
        assert_eq!(parent("C:\\a"), "C:\\");
        assert_eq!(parent("C:\\"), "C:\\");
        assert_eq!(join("C:\\", "x"), "C:\\x");
        assert_eq!(join("C:\\a", "x"), "C:\\a\\x");
        assert!(is_absolute("C:\\x") && !is_absolute("x\\y"));
        let t = template("Öffnen", "Öffnen");
        assert_eq!(u16::from_le_bytes([t[8], t[9]]), 9);
    }
}
