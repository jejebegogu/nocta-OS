//! Bekannte Ordner von Windows (KNOWNFOLDERID): Tabelle und die Klasse KnownFolderManager.
#![allow(non_snake_case)]
//!
//! Quellen: Microsoft-Dokumentation „KNOWNFOLDERID“ (Kennungen und Arten), „IKnownFolderManager“, „IKnownFolder“,
//! „KNOWNFOLDER_DEFINITION“ und „Known Folders“ (Namen); Reihenfolge der Methoden aus den Windows-Metadaten.
//!
//! Es gibt nur die festen Ordner aus der Tabelle. Eigene anmelden und Ordner verlegen geht nicht (KI-PE-087).

use super::gfx::com::*;
use super::sysinfo::{ensure_dir, profile_dir};
use super::{heap, shell32, wstr_len};
use crate::wow;

pub const CLASS: Iid = guid(0x4df0_c730, 0xdf9d, 0x4ae3, 0x9153_aa6b_82e9_795a);
const IMANAGER: Iid = guid(0x8be2_d872, 0x86aa, 0x4d47, 0xb776_32cc_a40c_7018);
const IFOLDER: Iid = guid(0x3aa7_af7e, 0x9b36, 0x420c, 0xa8e3_f77d_4674_a488);
const NOT_FOUND: HResult = 0x8007_0002_u32 as i32;

/// KF_CATEGORY
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Fixed = 2,
    Common = 3,
    User = 4,
}
/// Wo ein Ordner liegt: als CSIDL (Zahl), unter dem Profil oder an fester Stelle
enum At {
    Csidl(u32),
    Profile(&'static str),
    Fixed(&'static str),
}
type Entry = (&'static str, Iid, Kind, At);
/// Namen, wie sie Programme in Pfaden schreiben (`[{ProgramFilesX64}]`) und die Registry sie führt
static FOLDERS: [Entry; 45] = [
    ("Cache", guid(0x3524_81e8, 0x33be, 0x4251, 0xba85_6007_caed_cf9d), Kind::User, At::Csidl(0x20)),
    ("UserProgramFiles", guid(0x5cd7_aee2, 0x2219, 0x4a67, 0xb85d_6c9c_e156_60cb), Kind::User, At::Profile("AppData\\Local\\Programs")),
    (
        "UserProgramFilesCommon",
        guid(0xbcbd_3057, 0xca5c, 0x4622, 0xb42d_bc56_db0a_e516),
        Kind::User,
        At::Profile("AppData\\Local\\Programs\\Common"),
    ),
    ("ProgramFiles", guid(0x905e_63b6, 0xc1bf, 0x494e, 0xb29c_65b7_32d3_d21a), Kind::Fixed, At::Csidl(0x26)),
    ("ProgramFilesX64", guid(0x6d80_9377, 0x6af0, 0x444b, 0x8957_a377_3f02_200e), Kind::Fixed, At::Fixed("C:\\Program Files")),
    ("ProgramFilesX86", guid(0x7c5a_40ef, 0xa0fb, 0x4bfc, 0x874a_c0f2_e0b9_fa8e), Kind::Fixed, At::Csidl(0x2A)),
    ("ProgramFilesCommon", guid(0xf7f1_ed05, 0x9f6d, 0x47a2, 0xaaae_29d3_17c6_f066), Kind::Fixed, At::Csidl(0x2B)),
    (
        "ProgramFilesCommonX64",
        guid(0x6365_d5a7, 0x0f0d, 0x45e5, 0x87f6_0da5_6b6a_4f7d),
        Kind::Fixed,
        At::Fixed("C:\\Program Files\\Common Files"),
    ),
    ("ProgramFilesCommonX86", guid(0xde97_4d24, 0xd9c6, 0x4d3e, 0xbf91_f445_5120_b917), Kind::Fixed, At::Csidl(0x2C)),
    ("Local AppData", guid(0xf1b3_2785, 0x6fba, 0x4fcf, 0x9d55_7b8e_7f15_7091), Kind::User, At::Csidl(0x1C)),
    ("LocalAppDataLow", guid(0xa520_a1a4, 0x1780, 0x4ff6, 0xbd18_1673_43c5_af16), Kind::User, At::Profile("AppData\\LocalLow")),
    ("AppData", guid(0x3eb6_85db, 0x65f9, 0x4cf6, 0xa03a_e3ef_6572_9f3d), Kind::User, At::Csidl(0x1A)),
    ("Common AppData", guid(0x62ab_5d82, 0xfdc1, 0x4dc3, 0xa9dd_070d_1d49_5d97), Kind::Fixed, At::Csidl(0x23)),
    ("Desktop", guid(0xb4bf_cc3a, 0xdb2c, 0x424c, 0xb029_7fe9_9a87_c641), Kind::User, At::Csidl(0x10)),
    ("Personal", guid(0xfdd3_9ad0, 0x238f, 0x46af, 0xadb4_6c85_4803_69c7), Kind::User, At::Csidl(0x05)),
    ("Downloads", guid(0x374d_e290, 0x123f, 0x4565, 0x9164_39c4_925e_467b), Kind::User, At::Profile("Downloads")),
    ("My Music", guid(0x4bd8_d571, 0x6d19, 0x48d3, 0xbe97_4222_2008_0e43), Kind::User, At::Csidl(0x0D)),
    ("My Pictures", guid(0x33e2_8130, 0x4e1e, 0x4676, 0x835a_9839_5c3b_c3bb), Kind::User, At::Csidl(0x27)),
    ("My Video", guid(0x1898_9b1d, 0x99b5, 0x455b, 0x841c_ab7c_74e4_ddfc), Kind::User, At::Csidl(0x0E)),
    ("Favorites", guid(0x1777_f761, 0x68ad, 0x4d8a, 0x87bd_30b7_59fa_33dd), Kind::User, At::Csidl(0x06)),
    ("Programs", guid(0xa77f_5d77, 0x2e2b, 0x44c3, 0xa6a2_aba6_0105_4a51), Kind::User, At::Csidl(0x02)),
    ("Common Programs", guid(0x0139_d44e, 0x6afe, 0x49f2, 0x8690_3daf_cae6_ffb8), Kind::Common, At::Csidl(0x17)),
    ("Start Menu", guid(0x625b_53c3, 0xab48, 0x4ec1, 0xba1f_a1ef_4146_fc19), Kind::User, At::Csidl(0x0B)),
    ("Common Start Menu", guid(0xa411_5719, 0xd62e, 0x491d, 0xaa7c_e74b_8be3_b067), Kind::Common, At::Csidl(0x16)),
    ("Startup", guid(0xb97d_20bb, 0xf46a, 0x4c97, 0xba10_5e36_0843_0854), Kind::User, At::Csidl(0x07)),
    ("Common Startup", guid(0x82a5_ea35, 0xd9cd, 0x47c5, 0x9629_e15d_2f71_4e6e), Kind::Common, At::Csidl(0x18)),
    ("Common Desktop", guid(0xc4aa_340d, 0xf20f, 0x4863, 0xafef_f87e_f2e6_ba25), Kind::Common, At::Csidl(0x19)),
    ("Common Documents", guid(0xed48_24af, 0xdce4, 0x45a8, 0x81e2_fc79_6508_3634), Kind::Common, At::Csidl(0x2E)),
    ("Public", guid(0xdfdf_76a2, 0xc82a, 0x4d63, 0x906a_5644_ac45_7385), Kind::Fixed, At::Fixed("C:\\Users\\Public")),
    ("CommonMusic", guid(0x3214_fab5, 0x9757, 0x4298, 0xbb61_92a9_deaa_44ff), Kind::Common, At::Csidl(0x35)),
    ("CommonPictures", guid(0xb6eb_fb86, 0x6907, 0x413c, 0x9af7_4fc2_abf0_7cc5), Kind::Common, At::Csidl(0x36)),
    ("CommonVideo", guid(0x2400_183a, 0x6185, 0x49fb, 0xa2d8_4a39_2a60_2ba3), Kind::Common, At::Csidl(0x37)),
    ("Windows", guid(0xf38b_f404, 0x1d43, 0x42f2, 0x9305_67de_0b28_fc23), Kind::Fixed, At::Csidl(0x24)),
    ("System", guid(0x1ac1_4e77, 0x02e7, 0x4e5d, 0xb744_2eb1_ae51_98b7), Kind::Fixed, At::Csidl(0x25)),
    ("SystemX86", guid(0xd652_31b0, 0xb2f1, 0x4857, 0xa4ce_a8e7_c6ea_7d27), Kind::Fixed, At::Csidl(0x29)),
    ("Fonts", guid(0xfd22_8cb7, 0xae11, 0x4ae3, 0x864c_16f3_910a_b8fe), Kind::Fixed, At::Csidl(0x14)),
    ("Profile", guid(0x5e6c_858f, 0x0e22, 0x4760, 0x9afe_ea33_17b6_7173), Kind::Fixed, At::Csidl(0x28)),
    ("Templates", guid(0xa632_93e8, 0x664e, 0x48db, 0xa079_df75_9e05_09f7), Kind::User, At::Csidl(0x15)),
    ("Common Templates", guid(0xb942_37e7, 0x57ac, 0x4347, 0x9151_b08c_6c32_d1f7), Kind::Common, At::Csidl(0x2D)),
    ("SendTo", guid(0x8983_036c, 0x27c0, 0x404b, 0x8f08_102d_10dc_fd74), Kind::User, At::Csidl(0x09)),
    ("Recent", guid(0xae50_c081, 0xebd2, 0x438a, 0x8655_8a09_2e34_987a), Kind::User, At::Csidl(0x08)),
    ("Administrative Tools", guid(0x724e_f170, 0xa42d, 0x4fef, 0x9f26_b60e_846f_ba4f), Kind::User, At::Csidl(0x30)),
    ("Common Administrative Tools", guid(0xd038_4e7d, 0xbac3, 0x4797, 0x8f14_cba2_29b3_92b5), Kind::Common, At::Csidl(0x2F)),
    ("ResourceDir", guid(0x8ad1_0c31, 0x2adb, 0x4296, 0xa8f7_e470_1232_c972), Kind::Fixed, At::Csidl(0x38)),
    ("UserProfiles", guid(0x0762_d272, 0xc50a, 0x4bb0, 0xa382_697d_cd72_9b80), Kind::Fixed, At::Fixed("C:\\Users")),
];

fn entry(id: &Iid) -> Option<&'static Entry> {
    FOLDERS.iter().find(|f| f.1 == *id)
}
fn place(f: &Entry) -> Option<String> {
    match f.3 {
        At::Csidl(c) => shell32::csidl_path(c),
        At::Profile(rel) => Some(format!("{}\\{rel}", profile_dir())),
        At::Fixed(p) => Some(p.into()),
    }
}
/// Pfad eines bekannten Ordners; legt ihn an, wenn er fehlt
pub fn path(id: &Iid) -> Option<String> {
    let p = place(entry(id)?)?;
    ensure_dir(&p);
    Some(p)
}
/// Bekannter Ordner, in dem ein Pfad liegt (der tiefste zählt), und der Rest des Pfads
fn containing(p: &str, itself: bool) -> Option<(&'static Entry, String)> {
    let p = p.trim_end_matches('\\');
    let found = FOLDERS.iter().filter_map(|f| {
        let own = place(f)?;
        let rest = p.get(own.len()..).filter(|_| p[..own.len()].eq_ignore_ascii_case(&own))?;
        let below = rest.starts_with('\\');
        (below || itself && rest.is_empty()).then(|| (own.len(), f, rest.trim_start_matches('\\').to_string()))
    });
    // Bei gleichem Pfad (ProgramFiles und ProgramFilesX64) gilt der erste
    found.reduce(|a, b| if b.0 > a.0 { b } else { a }).map(|(_, f, rest)| (f, rest))
}

pub unsafe fn create(iid: *const Iid, out: *mut u8) -> HResult {
    give_as(iid, out, Manager)
}

// ---- IKnownFolderManager -------------------------------------------------------------------------

struct Manager;
interface!(MANAGER, [IMANAGER], {
    from_csidl => b"www", to_csidl => b"www", folder_ids => b"www", folder => b"www", folder_by_name => b"www",
    register => b"www", unregister => b"ww", from_path => b"wwww", from_id_list => b"www", redirect => b"wwwwwwww",
});
impl Class for Manager {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&MANAGER] }
    }
}
fn unsupported(what: &'static str) -> HResult {
    if first_time(what) {
        eprintln!("nocta-pe: KnownFolderManager: {what} gibt es noch nicht (KI-PE-087)");
    }
    E_NOTIMPL
}
unsafe extern "win64" fn from_csidl(_: usize, csidl: i32, out: *mut Iid) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let want = shell32::csidl_path(csidl as u32);
    let same = |f: &&Entry| matches!(f.3, At::Csidl(c) if c == csidl as u32);
    // Manche CSIDL sind nur ein zweiter Name, etwa 0 für den Desktop
    let other = |f: &&Entry| want.is_some() && place(f) == want;
    match FOLDERS.iter().find(same).or_else(|| FOLDERS.iter().find(other)) {
        Some(f) => {
            out.write_unaligned(f.1);
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn to_csidl(_: usize, id: *const Iid, out: *mut i32) -> HResult {
    if id.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    match entry(&id.read_unaligned()) {
        Some((_, _, _, At::Csidl(c))) => {
            out.write_unaligned(*c as i32);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}
unsafe extern "win64" fn folder_ids(_: usize, out: *mut u8, count: *mut u32) -> HResult {
    if out.is_null() || count.is_null() {
        return E_INVALIDARG;
    }
    let p = heap::malloc(FOLDERS.len() * 16) as *mut Iid;
    if p.is_null() {
        return fail(out, 0x8007_000E_u32 as i32); // E_OUTOFMEMORY
    }
    FOLDERS.iter().enumerate().for_each(|(i, f)| p.add(i).write_unaligned(f.1));
    wow::put_ptr(out, p as usize);
    count.write_unaligned(FOLDERS.len() as u32);
    S_OK
}
unsafe fn give_folder(out: *mut u8, f: Option<&'static Entry>) -> HResult {
    match f {
        Some(f) => give(out, Folder(f)),
        None => fail(out, if out.is_null() { E_INVALIDARG } else { NOT_FOUND }),
    }
}
unsafe extern "win64" fn folder(_: usize, id: *const Iid, out: *mut u8) -> HResult {
    if id.is_null() {
        return fail(out, E_INVALIDARG);
    }
    give_folder(out, entry(&id.read_unaligned()))
}
unsafe fn text(p: *const u16) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(p, wstr_len(p))))
}
unsafe extern "win64" fn folder_by_name(_: usize, name: *const u16, out: *mut u8) -> HResult {
    let Some(name) = text(name) else { return fail(out, E_INVALIDARG) };
    give_folder(out, FOLDERS.iter().find(|f| f.0.eq_ignore_ascii_case(&name)))
}
unsafe extern "win64" fn register(_: usize, _id: *const Iid, _definition: *const u8) -> HResult {
    unsupported("RegisterFolder")
}
unsafe extern "win64" fn unregister(_: usize, _id: *const Iid) -> HResult {
    unsupported("UnregisterFolder")
}
/// Ohne FFFP_NEARESTPARENTMATCH zählt nur der Ordner selbst
fn find(path: &str, nearest: bool) -> Option<&'static Entry> {
    containing(&path.replace('/', "\\"), true).filter(|(_, rest)| nearest || rest.is_empty()).map(|f| f.0)
}
unsafe extern "win64" fn from_path(_: usize, path: *const u16, mode: i32, out: *mut u8) -> HResult {
    let Some(p) = text(path) else { return fail(out, E_INVALIDARG) };
    give_folder(out, find(&p, mode == 1))
}
unsafe extern "win64" fn from_id_list(_: usize, list: *const u8, out: *mut u8) -> HResult {
    if list.is_null() {
        return fail(out, E_INVALIDARG);
    }
    give_folder(out, shell32::pidl_path(list).and_then(|p| find(&p, false)))
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn redirect(
    _: usize,
    _id: *const Iid,
    _window: usize,
    _flags: u32,
    _target: *const u16,
    _count: u32,
    _exclude: *const Iid,
    message: *mut u8,
) -> HResult {
    fail(message, unsupported("Redirect"))
}

// ---- IKnownFolder --------------------------------------------------------------------------------

struct Folder(&'static Entry);
interface!(FOLDER, [IFOLDER], {
    id => b"ww", category => b"ww", shell_item => b"wwww", folder_path => b"www", set_path => b"www", id_list => b"www",
    folder_type => b"ww", redirection => b"ww", definition => b"ww",
});
impl Class for Folder {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&FOLDER] }
    }
}
unsafe fn me(this: usize) -> &'static Entry {
    data::<Folder>(this).0
}
unsafe extern "win64" fn id(this: usize, out: *mut Iid) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(me(this).1);
    S_OK
}
unsafe extern "win64" fn category(this: usize, out: *mut i32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(me(this).2 as i32);
    S_OK
}
unsafe extern "win64" fn shell_item(this: usize, _flags: u32, iid: *const Iid, out: *mut u8) -> HResult {
    if iid.is_null() || out.is_null() {
        return fail(out, E_INVALIDARG);
    }
    match path(&me(this).1) {
        Some(p) => super::user32::shell_item(p, iid as usize, out as usize),
        None => fail(out, NOT_FOUND),
    }
}
unsafe extern "win64" fn folder_path(this: usize, flags: u32, out: *mut u8) -> HResult {
    shell32::SHGetKnownFolderPath(&me(this).1, flags, 0, out)
}
unsafe extern "win64" fn set_path(_: usize, _flags: u32, _path: *const u16) -> HResult {
    unsupported("SetPath")
}
unsafe extern "win64" fn id_list(this: usize, flags: u32, out: *mut u8) -> HResult {
    shell32::SHGetKnownFolderIDList(&me(this).1, flags, 0, out)
}
/// FOLDERTYPEID: was in einem Ordner vor allem liegt
fn type_of(f: &Entry) -> Iid {
    match f.0 {
        "Personal" | "Common Documents" => guid(0x7d49_d726, 0x3c21, 0x4f05, 0x99aa_fdc2_c947_4656),
        "My Pictures" | "CommonPictures" => guid(0xb369_0e58, 0xe961, 0x423b, 0xb687_386e_bfd8_3239),
        "My Video" | "CommonVideo" => guid(0x5fa9_6407, 0x7e77, 0x483c, 0xac93_691d_0585_0de8),
        "My Music" | "CommonMusic" => guid(0x94d6_ddcc, 0x4a68, 0x4175, 0xa374_bd58_4a51_0b78),
        _ => guid(0x5c4f_28b5, 0xf869, 0x4e84, 0x8e60_f11d_b97c_5cc7), // Generic
    }
}
unsafe extern "win64" fn folder_type(this: usize, out: *mut Iid) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(type_of(me(this)));
    S_OK
}
unsafe extern "win64" fn redirection(_: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(0); // Verlegen lässt sich hier kein Ordner
    S_OK
}
/// KNOWNFOLDER_DEFINITION; die Texte gibt das Programm einzeln mit CoTaskMemFree frei
unsafe extern "win64" fn definition(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (f, ps) = (me(this), wow::ptr_size());
    let name = ps; // hinter der Kategorie, bei x64 auf acht ausgerichtet
    let parent = name + 2 * ps;
    let relative = parent + 16;
    let attributes = relative + 6 * ps;
    std::ptr::write_bytes(out, 0, attributes + 8 + 16);
    (out as *mut i32).write_unaligned(f.2 as i32);
    wow::put_ptr(out.add(name), heap_text(f.0));
    // Eltern und Rest des Pfads gibt es nur bei Ordnern eines Benutzers und bei gemeinsamen
    if let Some((p, rest)) = place(f).filter(|_| f.2 != Kind::Fixed).and_then(|own| containing(&own, false)) {
        (out.add(parent) as *mut Iid).write_unaligned(p.1);
        wow::put_ptr(out.add(relative), heap_text(&rest));
    }
    (out.add(attributes) as *mut u32).write_unaligned(u32::MAX); // keine besonderen Dateiattribute
    (out.add(attributes + 8) as *mut Iid).write_unaligned(type_of(f));
    S_OK
}
unsafe fn heap_text(s: &str) -> usize {
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let p = heap::malloc(w.len() * 2) as *mut u16;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
    }
    p as usize
}
