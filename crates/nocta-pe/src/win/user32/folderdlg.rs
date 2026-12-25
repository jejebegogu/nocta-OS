//! shell32: SHBrowseForFolderA/W als eigener Vorlagendialog (Microsoft-Doku zu BROWSEINFO,
//! BrowseCallbackProc und den BFFM_*-Nachrichten).
//!
//! Statt einer Baumansicht zeigt der Dialog den aktuellen Ordner als Pfadfeld und seine
//! Unterordner als Liste („..“ führt nach oben, Doppelklick öffnet). Das Ergebnis ist eine
//! eigene PIDL, die SHGetPathFromIDList versteht. Grenzen: KI-PE-021.

use super::controls::{IDCANCEL, IDOK};
use super::filedlg::{dialog_template, get_text, is_absolute, join, parent, read_str, set_text, write_str, Item};
use super::*;
use crate::wow;

const ID_TITLE: usize = 0x3742;
const ID_PATH: usize = 0x3744;
const ID_LIST: usize = 0x3741;

const WM_INITDIALOG: u32 = 0x0110;
const LB_ADDSTRING: u32 = 0x0180;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_GETCURSEL: u32 = 0x0188;
const WM_USER: u32 = 0x0400;
const BFFM_INITIALIZED: u32 = 1;
const BFFM_SELCHANGED: u32 = 2;
const BFFM_SETSTATUSTEXTA: u32 = WM_USER + 100;
const BFFM_ENABLEOK: u32 = WM_USER + 101;
const BFFM_SETSELECTIONA: u32 = WM_USER + 102;
const BFFM_SETSELECTIONW: u32 = WM_USER + 103;
const BFFM_SETSTATUSTEXTW: u32 = WM_USER + 104;
const BFFM_SETOKTEXT: u32 = WM_USER + 105;
// BIF_RETURNONLYFSDIRS/BIF_EDITBOX/BIF_NEWDIALOGSTYLE: es gibt nur Dateisystem-Ordner, das Pfadfeld ist immer da
const BIF_BROWSEINCLUDEFILES: u32 = 0x4000;

struct State {
    dir: String,
    folders: Vec<String>,
    callback: usize,
    data: usize,
    result: Option<String>,
}

static STATES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

fn with_state<R>(dlg: usize, f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let v = STATES.lock().unwrap();
    let p = v.iter().find(|e| e.0 == dlg)?.1;
    // SAFETY: Der State lebt in browse, bis der modale Dialog beendet ist; Zugriff nur unter der Sperre
    Some(f(unsafe { &mut *(p as *mut State) }))
}

fn subfolders(dir: &str) -> Vec<String> {
    let mut v: Vec<String> = super::super::paths::to_unix(dir)
        .ok()
        .and_then(|p| std::fs::read_dir(p).ok())
        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort_by_key(|n| n.to_lowercase());
    if dir.trim_end_matches('\\').len() > 2 {
        v.insert(0, "..".into());
    }
    v
}

fn is_dir(win: &str) -> bool {
    super::super::paths::to_unix(win).is_ok_and(|p| p.is_dir())
}

fn notify(dlg: usize, msg: u32, lp: usize) {
    let Some((cb, data)) = with_state(dlg, |s| (s.callback, s.data)) else { return };
    if cb != 0 {
        // SAFETY: BrowseCallbackProc des Programms (hwnd, uMsg, lParam, lpData)
        unsafe { wow::call_app(cb, &[dlg, msg as usize, lp, data]) };
    }
}

/// Ordner wechseln, Anzeige füllen, Programm mit BFFM_SELCHANGED benachrichtigen
fn go(dlg: usize, dir: String) {
    let dir = if dir.len() == 2 { format!("{dir}\\") } else { dir };
    let Some(folders) = with_state(dlg, |s| {
        s.dir = dir.clone();
        s.folders = subfolders(&dir);
        s.folders.clone()
    }) else {
        return;
    };
    set_text(GetDlgItem(dlg, ID_PATH as i32), &dir);
    let list = GetDlgItem(dlg, ID_LIST as i32);
    send(list, LB_RESETCONTENT, 0, 0);
    for f in folders {
        let w: Vec<u16> = f.encode_utf16().chain([0]).collect();
        controls::with_charset(true, || send(list, LB_ADDSTRING, 0, w.as_ptr() as isize));
    }
    let pidl = super::super::shell32::make_pidl(&dir);
    notify(dlg, BFFM_SELCHANGED, pidl as usize);
    // SAFETY: eben angelegt; das Programm darf sie nur während des Rückrufs benutzen (Doku)
    unsafe { super::super::heap::free(pidl) };
}

fn enter(dlg: usize, name: &str) {
    let Some(dir) = with_state(dlg, |s| s.dir.clone()) else { return };
    let next = if name == ".." { parent(&dir) } else { join(&dir, name) };
    go(dlg, next);
}

extern "win64" fn folder_dlg_proc(dlg: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_INITDIALOG => {
            STATES.lock().unwrap().push((dlg, lp as usize));
            let dir = with_state(dlg, |s| s.dir.clone()).unwrap_or_default();
            go(dlg, dir);
            notify(dlg, BFFM_INITIALIZED, 0);
            1
        }
        BFFM_SETSELECTIONA | BFFM_SETSELECTIONW => {
            // wp TRUE: lp ist ein Pfad, sonst eine PIDL
            // SAFETY: Zeiger des Programms laut Doku
            let path = unsafe {
                if wp != 0 {
                    read_str(lp as usize, msg == BFFM_SETSELECTIONW)
                } else {
                    super::super::shell32::pidl_path(lp as *const u8)
                }
            };
            if let Some(p) = path.filter(|p| is_dir(p)) {
                go(dlg, p.trim_end_matches('\\').to_string());
            }
            1
        }
        BFFM_ENABLEOK => {
            EnableWindow(GetDlgItem(dlg, IDOK as i32), (lp != 0) as i32);
            1
        }
        BFFM_SETSTATUSTEXTA | BFFM_SETSTATUSTEXTW => 1, // keine Statuszeile im Dialog
        BFFM_SETOKTEXT => {
            // SAFETY: Unicode-Text des Programms
            if let Some(t) = unsafe { read_str(lp as usize, true) } {
                set_text(GetDlgItem(dlg, IDOK as i32), &t);
            }
            1
        }
        0x0111 => {
            // WM_COMMAND
            let (id, code) = (wp & 0xFFFF, (wp >> 16) & 0xFFFF);
            match (id, code) {
                (IDOK, _) => {
                    let typed = get_text(GetDlgItem(dlg, ID_PATH as i32)).trim().to_string();
                    let cur = with_state(dlg, |s| s.dir.clone()).unwrap_or_default();
                    let full = if typed.is_empty() {
                        cur
                    } else if is_absolute(&typed) {
                        typed
                    } else {
                        join(&cur, &typed)
                    };
                    if is_dir(&full) {
                        with_state(dlg, |s| s.result = Some(full));
                        super::dialogs::EndDialog(dlg, IDOK as isize);
                    } else {
                        controls::message_box(
                            dlg,
                            nocta_i18n::tf!("{full}\nDer Ordner existiert nicht.", "{full}\nThe folder does not exist."),
                            Some(nocta_i18n::pick("Ordner suchen", "Browse for Folder").into()),
                            0x30,
                        );
                    }
                }
                (IDCANCEL, _) => {
                    super::dialogs::EndDialog(dlg, IDCANCEL as isize);
                }
                (ID_LIST, 2) => {
                    // LBN_DBLCLK: Ordner öffnen
                    let i = send(GetDlgItem(dlg, ID_LIST as i32), LB_GETCURSEL, 0, 0);
                    if let Some(name) = with_state(dlg, |s| s.folders.get(i.max(0) as usize).cloned()).flatten().filter(|_| i >= 0) {
                        enter(dlg, &name);
                    }
                }
                _ => {}
            }
            1
        }
        _ => 0,
    }
}

fn template(title: &str) -> Vec<u8> {
    const CHILD: u32 = 0x5000_0000;
    const TAB: u32 = 0x0001_0000;
    const BORDER: u32 = 0x0080_0000;
    const VSCROLL: u32 = 0x0020_0000;
    let items: [Item; 6] = [
        (0x82, ID_TITLE, CHILD, 6, 6, 248, 18, title),
        (0x82, 0xFFFF, CHILD, 6, 28, 40, 10, nocta_i18n::pick("Ordner:", "Folder:")),
        (0x81, ID_PATH, CHILD | TAB | BORDER | 0x80, 48, 26, 206, 12, ""),
        (0x83, ID_LIST, CHILD | TAB | BORDER | VSCROLL | 0x1, 6, 44, 248, 92, ""),
        (0x80, IDOK, CHILD | TAB | 0x1, 148, 144, 50, 14, "OK"),
        (0x80, IDCANCEL, CHILD | TAB, 204, 144, 50, 14, nocta_i18n::pick("Abbrechen", "Cancel")),
    ];
    dialog_template(nocta_i18n::pick("Ordner suchen", "Browse for Folder"), 260, 164, &items)
}

/// BROWSEINFO: hwndOwner, pidlRoot, pszDisplayName, lpszTitle, ulFlags, lpfn, lParam, iImage
unsafe fn browse(bi: usize, wide: bool) -> usize {
    if bi == 0 {
        teb::set_last_error(87);
        return 0;
    }
    let w = wow::ptr_size();
    let ptr = |i: usize| wow::get_ptr((bi + i * w) as *const u8);
    let (owner, root, display, title) = (ptr(0), ptr(1), ptr(2), ptr(3));
    let flags = *((bi + 4 * w) as *const u32);
    let (callback, data) = (ptr(5), ptr(6));
    if flags & BIF_BROWSEINCLUDEFILES != 0 {
        eprintln!("nocta-pe: SHBrowseForFolder: BIF_BROWSEINCLUDEFILES wird nicht unterstützt (nur Ordner wählbar)");
    }
    let start = super::super::shell32::pidl_path(root as *const u8).unwrap_or_else(super::super::paths::current_dir_windows);
    let title = read_str(title, wide).unwrap_or_default();
    let Some(path) = pick(owner, start, &title, callback, data) else { return 0 };
    if display != 0 {
        let name = path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(&path).to_string();
        let _ = write_str(display, 260, &name, wide); // MAX_PATH laut Doku
    }
    super::super::shell32::make_pidl(&path) as usize
}

/// Ordner wählen (auch für IFileDialog mit FOS_PICKFOLDERS); None = abgebrochen/keine Anzeige
pub(super) fn pick(owner: usize, start: String, title: &str, callback: usize, data: usize) -> Option<String> {
    if !ui(super::ensure_wl) {
        eprintln!("nocta-pe: Ordnerauswahl ohne Anzeige (kein Wayland-Compositor)");
        return None;
    }
    let mut state = Box::new(State { dir: start, folders: Vec::new(), callback, data, result: None });
    let sp = &mut *state as *mut State as usize;
    let tpl = template(title);
    // SAFETY: tpl ist eine gültige Dialogvorlage, der State lebt bis nach dem modalen Dialog
    let r = unsafe {
        super::dialogs::DialogBoxIndirectParamW(0, tpl.as_ptr() as usize, owner, folder_dlg_proc as *const () as usize, sp as isize)
    };
    STATES.lock().unwrap().retain(|e| e.1 != sp);
    state.result.take().filter(|_| r == IDOK as isize)
}

unsafe extern "win64" fn SHBrowseForFolderW(bi: usize) -> usize {
    browse(bi, true)
}
unsafe extern "win64" fn SHBrowseForFolderA(bi: usize) -> usize {
    browse(bi, false)
}

pub fn shell32_exports() -> ExportTable {
    vec![("SHBrowseForFolderW", SHBrowseForFolderW as *const () as usize), ("SHBrowseForFolderA", SHBrowseForFolderA as *const () as usize)]
}
