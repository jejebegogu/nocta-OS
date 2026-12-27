//! Eigene Implementierungen von Windows-Systembibliotheken.
//!
//! Jede „DLL“ ist ein Rust-Modul, das eine Liste `(Name, Adresse)` exportiert. Funktionen
//! verwenden die Windows-x64-Aufrufkonvention (`extern "win64"`). Variadische Funktionen
//! (printf & Co.) werden über kleine Assembler-Trampoline in `va_list`-Funktionen überführt.
//!
//! Grundsatz (SPEC §7, keine vorgetäuschten Funktionen): Was nicht implementiert ist, wird
//! **nicht** still mit Erfolg beantwortet. Fehlende Importe werden beim Laden mit einem Stub
//! belegt, der beim ersten Aufruf mit klarer Meldung abbricht.

mod absent;
mod accprop;
mod aclapi;
pub mod advapi32;
pub mod aio;
mod appchain;
mod audio;
pub mod authenticode;
mod avl;
mod bcrypt;
mod bindctx;
mod capi;
mod capikey;
mod certchain;
mod certfind;
mod certmsg;
mod certstore;
mod changenotify;
mod chromium;
mod clientparts;
pub mod comctl32;
mod comrest;
mod coninput;
mod console;
mod cputopo;
mod credentials;
mod crl;
mod crtextra;
pub(crate) use crtextra::without_locale;
mod crtfiles;
pub mod crtmath;
pub mod crtmisc;
mod crtrest;
mod crypt32;
pub mod cxxeh;
mod cxxeh32;
mod cxxeh4;
mod davclnt;
mod dbghelp;
pub mod desktop;
mod devices;
mod dirwatch;
mod dispatch;
mod display;
mod dpapi;
mod dropfiles;
mod dwrite;
mod eventlog;
mod fiber;
pub mod filemap;
mod filesec;
mod filestream;
pub mod fs;
mod fsextra;
pub mod gdi32;
mod gdiplus;
mod gfx;
pub mod handles;
pub mod hashes;
pub mod heap;
mod hstring;
mod http;
pub mod icons;
mod ink;
mod iphlpapi;
mod jobs;
pub mod kernel32;
mod kernelmore;
mod kernelx;
pub mod keyboard;
mod keymap;
mod knownfolders;
mod memstream;
mod mf;
mod mlang;
mod mmdevapi;
mod modhead;
mod moniker;
mod mpr;
pub(crate) mod msi;
mod msisign;
mod msixsign;
pub mod msvcrt;
pub(crate) mod msxml;
mod ncrypt;
mod netapi;
mod netchange;
mod netdb;
mod nethandle;
mod netinfo;
mod netlist;
pub mod nls;
mod nlsenum;
mod normaliz;
mod ntfile;
mod ntstr;
mod objinfo;
pub mod ole32;
pub mod oleaut32;
mod pathcch;
pub mod paths;
mod pkgvfs;
pub mod printf;
pub mod process;
mod procinfo;
mod procmore;
mod propstore;
mod propsys;
mod resupdate;
mod rot;
pub(crate) mod rpc;
mod rpcrt4;
pub mod rsrc;
mod rtl;
pub mod scanf;
mod schannel;
mod secur32;
pub mod security;
pub mod seh;
pub mod seh32;
pub mod services;
mod setupparts;
mod shared;
pub mod shell32;
mod shellfolder;
pub mod shelllink;
mod shlwapi;
mod slc;
pub mod stdio;
pub(crate) mod suspend;
pub mod sync;
mod sysicons;
pub mod sysinfo;
pub mod sysmisc;
pub mod sysparams;
mod threadpool;
mod toolhelp;
mod trust;
mod trustreg;
pub mod ucrt;
mod unsupported;
pub mod user32;
pub mod userdata;
mod vcrt;
pub(crate) mod version;
pub mod vulkan;
mod waveout;
mod webbrowser;
mod webservices;
mod websocket;
mod weburl;
mod wic;
mod winhttp;
mod wininet;
mod winmm;
mod winrt;
mod winrtclass;
mod winrtpackages;
mod winrturi;
pub mod wl;
mod wow32k;
mod ws2_32;
mod wsacat;
mod xmllite;
pub mod xproc;
mod zonerule;

use std::sync::Mutex;

/// Ein exportiertes Symbol: Funktion oder Datenobjekt (Adresse).
pub type ExportTable = Vec<(&'static str, usize)>;

/// PATH des Linux-Systems merken: Windows-Programme setzen PATH auf ihre eigenen Ordner, wir
/// brauchen aber weiter `xdg-open`, `pw-play` und das Terminal.
/// `true` beim ersten Windows-Programm, also wenn der Aufruf aus Linux kommt.
pub fn remember_host_path() -> bool {
    let first = std::env::var_os("NOCTA_HOST_PATH").is_none();
    if first {
        std::env::set_var("NOCTA_HOST_PATH", std::env::var_os("PATH").unwrap_or_default());
    }
    first
}
/// Linux-Programm starten, unabhängig von dem PATH, den das Windows-Programm gesetzt hat
pub fn host_command(program: &str) -> std::process::Command {
    let mut c = std::process::Command::new(program);
    if let Some(p) = std::env::var_os("NOCTA_HOST_PATH") {
        c.env("PATH", p);
    }
    c
}

/// Normalisiert DLL-Namen: Kleinbuchstaben, ohne `.dll`.
pub fn normalize_dll(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_string()
}

/// Liefert die Exporttabelle einer eingebauten DLL.
/// 32-Bit-Fassung einer eingebauten Funktion, falls sie Strukturen mit Zeigern umsetzen muss
/// (W9 Stufe 2, D-030). `None` = die normale Funktion passt auch für 32 Bit.
pub fn override32(dll: &str, name: &str) -> Option<usize> {
    match normalize_dll(dll).as_str() {
        "user32" => user32::override32(name),
        "kernel32" | "kernelbase" | "ntdll" => wow32k::override32(name).or_else(|| seh32::override32(name)),
        "rpcrt4" => rpc::override32(name),
        "shell32" => wow32k::override32_shell(name),
        "msvcrt" | "vcruntime140" | "ucrtbase" => cxxeh32::override32(name),
        _ => None,
    }
}

/// Name einer eingebauten Funktion, die Programme per Ordinalzahl importieren.
/// Die Ordinalzahlen von oleaut32 sind seit Windows NT fest und stehen in den Importbibliotheken.
pub fn ordinal_name(dll: &str, ordinal: u16) -> Option<&'static str> {
    let d = normalize_dll(dll);
    if d == "ws2_32" || d == "wsock32" {
        return ws2_32::ordinal_name(ordinal);
    }
    match (d.as_str(), ordinal) {
        ("msi", n) => msi::ordinal_name(n),
        // shell32: Ordinalzahlen laut Microsoft-Dokumentation der jeweiligen Funktion
        ("shell32", 2) => Some("SHChangeNotifyRegister"),
        ("shell32", 4) => Some("SHChangeNotifyDeregister"),
        ("shell32", 16) => Some("ILFindLastID"),
        ("shell32", 17) => Some("ILRemoveLastID"),
        ("shell32", 18) => Some("ILClone"),
        ("shell32", 19) => Some("ILCloneFirst"),
        ("shell32", 21) => Some("ILIsEqual"),
        ("shell32", 23) => Some("ILIsParent"),
        ("shell32", 24) => Some("ILFindChild"),
        ("shell32", 25) => Some("ILCombine"),
        ("shell32", 100) => Some("SHRestricted"),
        ("shell32", 152) => Some("ILGetSize"),
        ("shell32", 153) => Some("ILGetNext"),
        ("shell32", 155) => Some("ILFree"),
        ("shell32", 165) => Some("SHCreateDirectory"),
        ("shell32", 190) => Some("ILCreateFromPathW"),
        ("shell32", 644) => Some("SHChangeNotification_Lock"),
        ("shell32", 645) => Some("SHChangeNotification_Unlock"),
        // d2d1: Reihenfolge der Funktionen im Kopf d2d1.h, so stehen sie auch in den Importbibliotheken
        ("d2d1", 1) => Some("D2D1CreateFactory"),
        ("d2d1", 2) => Some("D2D1MakeRotateMatrix"),
        ("d2d1", 3) => Some("D2D1MakeSkewMatrix"),
        ("d2d1", 4) => Some("D2D1IsMatrixInvertible"),
        ("d2d1", 5) => Some("D2D1InvertMatrix"),
        ("oleaut32", 2) => Some("SysAllocString"),
        ("shell32", 680) => Some("IsUserAnAdmin"),
        ("shlwapi", 12) => Some("SHCreateMemStream"),
        ("shlwapi", 176) => Some("IUnknown_QueryService"),
        ("shlwapi", 219) => Some("QISearch"),
        ("shlwapi", 437) => Some("IsOS"),
        ("oleaut32", 3) => Some("SysReAllocString"),
        ("oleaut32", 4) => Some("SysAllocStringLen"),
        ("oleaut32", 5) => Some("SysReAllocStringLen"),
        ("oleaut32", 6) => Some("SysFreeString"),
        ("oleaut32", 7) => Some("SysStringLen"),
        ("oleaut32", 8) => Some("VariantInit"),
        ("oleaut32", 9) => Some("VariantClear"),
        ("oleaut32", 10) => Some("VariantCopy"),
        ("oleaut32", 12) => Some("VariantChangeType"),
        ("oleaut32", 147) => Some("VariantChangeTypeEx"),
        ("oleaut32", 161) => Some("LoadTypeLib"),
        ("oleaut32", 162) => Some("LoadRegTypeLib"),
        ("oleaut32", 163) => Some("RegisterTypeLib"),
        ("oleaut32", 164) => Some("QueryPathOfRegTypeLib"),
        ("oleaut32", 186) => Some("UnRegisterTypeLib"),
        ("oleaut32", 183) => Some("LoadTypeLibEx"),
        ("oleaut32", 184) => Some("SystemTimeToVariantTime"),
        ("oleaut32", 185) => Some("VariantTimeToSystemTime"),
        ("oleaut32", 200) => Some("GetErrorInfo"),
        ("oleaut32", 201) => Some("SetErrorInfo"),
        ("oleaut32", 149) => Some("SysStringByteLen"),
        ("oleaut32", 150) => Some("SysAllocStringByteLen"),
        ("oleaut32", 15) => Some("SafeArrayCreate"),
        ("oleaut32", 16) => Some("SafeArrayDestroy"),
        ("oleaut32", 17) => Some("SafeArrayGetDim"),
        ("oleaut32", 18) => Some("SafeArrayGetElemsize"),
        ("oleaut32", 19) => Some("SafeArrayGetUBound"),
        ("oleaut32", 20) => Some("SafeArrayGetLBound"),
        ("oleaut32", 21) => Some("SafeArrayLock"),
        ("oleaut32", 22) => Some("SafeArrayUnlock"),
        ("oleaut32", 23) => Some("SafeArrayAccessData"),
        ("oleaut32", 24) => Some("SafeArrayUnaccessData"),
        ("oleaut32", 25) => Some("SafeArrayGetElement"),
        ("oleaut32", 26) => Some("SafeArrayPutElement"),
        ("oleaut32", 27) => Some("SafeArrayCopy"),
        ("oleaut32", 40) => Some("SafeArrayRedim"),
        ("oleaut32", 74) => Some("VarR4FromStr"),
        ("oleaut32", 77) => Some("SafeArrayGetVartype"),
        ("oleaut32", 148) => Some("SafeArrayPtrOfIndex"),
        ("oleaut32", 277) => Some("VarUI4FromStr"),
        ("oleaut32", 314) => Some("VarBstrCmp"),
        ("oleaut32", 411) => Some("SafeArrayCreateVector"),
        ("comctl32", 17) => Some("InitCommonControls"),
        ("comctl32", 380) => Some("LoadIconMetric"),
        ("comctl32", 381) => Some("LoadIconWithScaleDown"),
        ("comctl32", 410) => Some("SetWindowSubclass"),
        ("comctl32", 411) => Some("GetWindowSubclass"),
        ("comctl32", 412) => Some("RemoveWindowSubclass"),
        ("comctl32", 413) => Some("DefSubclassProc"),
        _ => None,
    }
}

pub fn builtin_exports(dll: &str) -> Option<ExportTable> {
    let n = normalize_dll(dll);
    // API-Sets der Kernfunktionen (api-ms-win-core-*) zeigen auf kernel32, wie unter Windows
    // auf kernelbase; die Registry-Gruppe gehört zu advapi32 (eigener Eintrag unten)
    let n = if n.starts_with("api-ms-win-core-winrt-") || n.starts_with("api-ms-win-core-com-") { "combase".to_string() } else { n };
    let n = if (n.starts_with("api-ms-win-core-") || n.starts_with("api-ms-win-appmodel-")) && !n.starts_with("api-ms-win-core-registry-") {
        "kernel32".to_string()
    } else {
        n
    };
    let n = if ["core-registry-", "security-", "eventing-"].iter().any(|g| n.strip_prefix("api-ms-win-").is_some_and(|r| r.starts_with(g)))
    {
        "advapi32".to_string()
    } else {
        n
    };
    let n = if n.starts_with("api-ms-win-shcore-") { "shcore".to_string() } else { n };
    let n = if n.starts_with("api-ms-win-power-") { "powrprof".to_string() } else { n };
    let n = if n.starts_with("api-ms-win-downlevel-shell32-") { "shell32".to_string() } else { n };
    let table = match n.as_str() {
        "kernel32" | "kernelbase" => {
            let mut t = kernel32::exports();
            t.extend(fs::exports());
            t.extend(filemap::exports());
            t.extend(fsextra::exports());
            t.extend(aio::exports());
            t.extend(jobs::exports());
            t.extend(kernelmore::exports());
            t.extend(fiber::exports());
            t.extend(cputopo::exports());
            t.extend(coninput::exports());
            t.extend(procmore::exports());
            t.extend(threadpool::exports());
            t.extend(dirwatch::changes_exports());
            t.extend(pathcch::exports());
            t.extend(kernelx::exports());
            t.extend(procinfo::exports());
            t.extend(sync::exports());
            t.extend(toolhelp::exports());
            t.extend(dirwatch::kernel32_exports());
            t.extend(process::exports());
            t.extend(seh::kernel32_exports());
            t.extend(crtmisc::kernel32_exports());
            t.extend(rsrc::kernel32_exports());
            t.extend(resupdate::exports());
            t.extend(sysinfo::exports());
            t.extend(sysmisc::exports());
            t.extend(suspend::exports());
            t.extend(normaliz::exports());
            t.extend(console::exports());
            t.extend(nls::kernel32_exports());
            t.extend(nlsenum::exports());
            t.extend(chromium::exports());
            Some(t)
        }
        "ntdll" => {
            let mut t = seh::kernel32_exports();
            t.extend(aio::ntdll_exports());
            t.extend(kernelmore::ntdll_exports());
            t.extend(filemap::ntdll_exports());
            t.extend(ntfile::exports());
            t.extend(rtl::exports());
            t.extend(advapi32::ntdll_exports());
            t.extend(objinfo::exports());
            t.extend(avl::exports());
            t.extend(ntstr::exports());
            t.extend(aclapi::ntdll_exports());
            t.push(("__C_specific_handler", seh::__C_specific_handler as *const () as usize));
            Some(t)
        }
        "msvcrt" => {
            let mut t = msvcrt::exports();
            t.extend(stdio::exports());
            t.extend(sync::msvcrt_exports());
            t.extend(crtmath::exports());
            t.extend(scanf::msvcrt_exports());
            t.extend(crtmisc::msvcrt_exports());
            t.extend(crtextra::exports());
            t.extend(crtrest::exports());
            t.extend(vcrt::exports());
            t.extend(crtfiles::exports());
            t.extend(coninput::crt_exports());
            t.extend(procmore::crt_exports());
            t.extend(cxxeh::vcruntime_exports());
            t.extend(seh32::x86_crt_exports());
            Some(t)
        }
        "user32" => {
            let mut t = user32::exports();
            t.extend(dirwatch::user32_exports());
            t.extend(gdi32::user32_exports());
            t.extend(rsrc::user32_exports());
            t.extend(sysinfo::user32_exports());
            t.extend(nls::user32_exports());
            t.extend(sysparams::exports());
            t.extend(keyboard::exports());
            t.extend(display::exports());
            t.extend(icons::exports());
            t.extend(desktop::user32_exports());
            Some(t)
        }
        "gdi32" => {
            let mut t = gdi32::exports();
            t.extend(absent::gdi32_exports());
            Some(t)
        }
        "mscms" => Some(absent::mscms_exports()),
        "msimg32" => Some(gdi32::msimg32_exports()),
        "gdiplus" => Some(gdiplus::exports()),
        "comctl32" => Some({
            let mut t = comctl32::exports();
            t.extend(user32::taskdlg_exports());
            t
        }),
        "ole32" | "combase" => {
            let mut t = ole32::exports();
            t.extend(absent::winrt_exports());
            t.extend(hstring::exports());
            t.extend(winrt::exports());
            t.extend(comrest::exports());
            t.extend(absent::ole_exports());
            t.extend(moniker::exports());
            t.extend(rot::exports());
            t.extend(bindctx::exports());
            Some(t)
        }
        "dwrite" => Some(dwrite::exports()),
        "oleaut32" => Some(oleaut32::exports()),
        "version" => Some(version::exports()),
        "bcrypt" => Some(bcrypt::exports()),
        "propsys" => Some(propsys::exports()),
        "ws2_32" | "wsock32" => {
            let mut t = ws2_32::exports();
            t.extend(netdb::exports());
            t.extend(wsacat::exports());
            Some(t)
        }
        "iphlpapi" => {
            let mut t = iphlpapi::exports();
            t.extend(netchange::exports());
            Some(t)
        }
        "winhttp" => Some(winhttp::exports()),
        "wininet" => Some(wininet::exports()),
        "rpcrt4" => {
            let mut t = rpcrt4::exports();
            t.extend(rpc::exports());
            Some(t)
        }
        "secur32" | "sspicli" => {
            let mut t = secur32::exports();
            t.extend(chromium::secur32_exports());
            Some(t)
        }
        "mswsock" => Some(ws2_32::mswsock_exports()),
        "msi" => Some(msi::exports()),
        "mmdevapi" => Some(mmdevapi::exports()),
        "avrt" => Some(mmdevapi::avrt_exports()),
        "winmm" => {
            let mut t = winmm::exports();
            t.extend(waveout::exports());
            Some(t)
        }
        "vulkan-1" if vulkan::available() => Some(vulkan::exports()),
        "psapi" => Some(toolhelp::psapi_exports()),
        "crypt32" | "dpapi" => {
            let mut t = crypt32::exports();
            t.extend(dpapi::exports());
            t.extend(certstore::exports());
            t.extend(certchain::exports());
            t.extend(certfind::exports());
            t.extend(certmsg::exports());
            t.extend(trustreg::crypt_exports());
            Some(t)
        }
        "userenv" => {
            let mut t = kernelmore::userenv_exports();
            t.extend(chromium::userenv_exports());
            Some(t)
        }
        "bcryptprimitives" => Some(kernelmore::bcryptprimitives_exports()),
        "shlwapi" => {
            let mut t = shlwapi::exports();
            t.extend(shellfolder::shlwapi_exports());
            t.extend(advapi32::shlwapi_exports());
            t.extend(filestream::exports());
            Some(t)
        }
        "comdlg32" => Some(user32::comdlg32_exports()),
        "wtsapi32" => Some(sysmisc::wtsapi32_exports()),
        "uxtheme" => Some(desktop::uxtheme_exports()),
        "dbghelp" | "imagehlp" => Some(dbghelp::exports()),
        "dwmapi" => Some(desktop::dwmapi_exports()),
        "dxgi" => Some(absent::dxgi_exports()),
        "d3d11" => Some(absent::d3d11_exports()),
        "d2d1" => Some(gfx::d2d::exports()),
        "windowscodecs" => Some(wic::exports()),
        "d3d10" | "d3d10_1" => Some(gfx::d3d10::exports()),
        "oleacc" => Some(absent::oleacc_exports()),
        "urlmon" => Some(absent::urlmon_exports()),
        "pdh" => Some(absent::pdh_exports()),
        "uiautomationcore" => Some(absent::uia_exports()),
        "powrprof" => Some(procinfo::power_exports()),
        "setupapi" => Some(devices::setupapi_exports()),
        "cfgmgr32" => Some(devices::cfgmgr32_exports()),
        "bthprops.cpl" | "bthprops" => Some(devices::bluetooth_exports()),
        "hid" => Some(devices::hid_exports()),
        "winusb" => Some(devices::winusb_exports()),
        "shcore" => Some(desktop::shcore_exports()),
        "mlang" => Some(mlang::exports()),
        "normaliz" => Some(normaliz::exports()),
        "mpr" => Some(mpr::exports()),
        "msxml6" => Some(msxml::exports()),
        "webservices" => Some(webservices::exports()),
        "xmllite" => Some(xmllite::exports()),
        "imm32" => Some(desktop::imm32_exports()),
        "slc" | "sppc" => Some(slc::exports()),
        "netapi32" => {
            let mut t = netapi::netapi32_exports();
            t.extend(davclnt::exports());
            Some(t)
        }
        "davclnt" | "davhlpr" => Some(davclnt::exports()),
        "dhcpcsvc" => Some(netapi::dhcpcsvc_exports()),
        "wevtapi" => Some(netapi::wevtapi_exports()),
        "winspool.drv" | "winspool" => Some(netapi::winspool_exports()),
        "mfplat" => Some(mf::exports()),
        "ncrypt" => Some(ncrypt::exports()),
        "credui" => Some(netapi::credui_exports()),
        "wintrust" => {
            let mut t = trust::wintrust_exports();
            t.extend(trustreg::wintrust_exports());
            Some(t)
        }
        // RichEdit: Laden genügt, die Fensterklassen sind eingebaut (user32/richedit.rs)
        "msftedit" | "riched20" | "riched32" => Some(Vec::new()),
        "shell32" => {
            let mut t = shell32::exports();
            t.extend(user32::folderdlg_exports());
            t.extend(user32::shellitem_exports());
            t.extend(icons::shell32_exports());
            t.extend(shellfolder::shell32_exports());
            t.extend(changenotify::exports());
            t.extend(dropfiles::exports());
            t.extend(chromium::shell32_exports());
            // shell32 exportiert die Str*-Funktionen von shlwapi ebenfalls (Weiterleitungen)
            t.extend(shlwapi::exports().into_iter().filter(|(n, _)| n.starts_with("Str")));
            Some(t)
        }
        // shfolder.dll: nur SHGetFolderPathA/W (Weiterleitung an shell32)
        "shfolder" => Some(shell32::exports().into_iter().filter(|(n, _)| n.starts_with("SHGetFolderPath")).collect()),
        "advapi32" | "cryptbase" => {
            let mut t = advapi32::exports();
            t.extend(security::exports());
            t.extend(filesec::exports());
            t.extend(aclapi::exports());
            t.push(("SystemFunction036", bcrypt::SystemFunction036 as *const () as usize));
            t.extend(capi::exports());
            t.extend(capikey::exports());
            t.extend(eventlog::exports());
            t.extend(services::exports());
            t.extend(credentials::exports());
            t.extend(chromium::advapi32_exports());
            Some(t)
        }
        "vcruntime140" | "vcruntime140_1" => {
            let mut t = ucrt::vcruntime_exports();
            t.extend(seh32::x86_crt_exports());
            Some(t)
        }
        "ucrtbase" | "api-ms-win-crt-private-l1-1-0" => Some(ucrt::private_exports()),
        n if ucrt::is_ucrt_name(n) => Some(ucrt::exports()),
        _ => None,
    };
    // Dazu, was es ausdrücklich nicht gibt; manche DLLs bestehen nur daraus
    let extra = unsupported::exports(match n.as_str() {
        "kernelbase" => "kernel32",
        "bthprops.cpl" => "bthprops",
        "sspicli" => "secur32",
        "imagehlp" => "dbghelp",
        "wsock32" => "ws2_32",
        "cryptbase" => "advapi32",
        n => n,
    });
    let mut more = setupparts::exports(&n);
    more.extend(clientparts::exports(&n));
    if extra.is_empty() && more.is_empty() {
        return table;
    }
    let mut table = table.unwrap_or_default();
    table.extend(extra);
    table.extend(more);
    Some(table)
}

/// Ist die DLL eingebaut (auch wenn einzelne Funktionen fehlen)?
pub fn is_builtin(dll: &str) -> bool {
    builtin_exports(dll).is_some()
}

// ---------------------------------------------------------------------------------------
// Stubs für nicht implementierte Importe

struct Missing {
    dll: String,
    name: String,
}

static MISSING: Mutex<Vec<Missing>> = Mutex::new(Vec::new());

extern "win64" fn missing_called(idx: usize) -> ! {
    let (dll, name) = MISSING.lock().map(|m| m.get(idx).map(|e| (e.dll.clone(), e.name.clone()))).ok().flatten().unwrap_or_default();
    eprintln!("nocta-pe: Programm rief nicht implementierte Funktion {dll}!{name} auf – Abbruch.");
    eprintln!("nocta-pe: Bitte in COMPATIBILITY.md eintragen, damit sie implementiert wird.");
    std::process::exit(127);
}

/// Erzeugt einen ausführbaren Stub, der `missing_called(index)` anspringt.
pub fn make_missing_stub(dll: &str, name: &str) -> usize {
    const STUB_SIZE: usize = 24;
    const PER_PAGE: usize = 4096 / STUB_SIZE;
    static PAGE: Mutex<(usize, usize)> = Mutex::new((0, PER_PAGE));
    let idx = {
        let mut m = MISSING.lock().unwrap();
        m.push(Missing { dll: normalize_dll(dll), name: name.to_string() });
        m.len() - 1
    };
    let mut page = PAGE.lock().unwrap();
    if page.1 == PER_PAGE {
        let p = unsafe {
            libc::mmap(std::ptr::null_mut(), 4096, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0)
        };
        assert!(p != libc::MAP_FAILED, "mmap für Stubs fehlgeschlagen");
        *page = (p as usize, 0);
    }
    let addr = page.0 + page.1 * STUB_SIZE;
    page.1 += 1;
    let mut code = Vec::with_capacity(STUB_SIZE);
    code.extend_from_slice(&[0x48, 0xB9]); // mov rcx, imm64
    code.extend_from_slice(&(idx as u64).to_le_bytes());
    code.extend_from_slice(&[0x48, 0xB8]); // mov rax, imm64
    code.extend_from_slice(&(missing_called as *const () as usize as u64).to_le_bytes());
    code.extend_from_slice(&[0xFF, 0xE0]); // jmp rax
    code.resize(STUB_SIZE, 0xCC);
    unsafe {
        libc::mprotect(page.0 as *mut _, 4096, libc::PROT_READ | libc::PROT_WRITE);
        std::ptr::copy_nonoverlapping(code.as_ptr(), addr as *mut u8, STUB_SIZE);
        libc::mprotect(page.0 as *mut _, 4096, libc::PROT_READ | libc::PROT_EXEC);
    }
    addr
}

/// Hilfen für C-Strings aus Windows-Programmen.
pub(crate) unsafe fn cstr_bytes<'a>(p: *const u8) -> &'a [u8] {
    if p.is_null() {
        return &[];
    }
    std::ffi::CStr::from_ptr(p as *const libc::c_char).to_bytes()
}

pub(crate) unsafe fn wstr_len(p: *const u16) -> usize {
    if p.is_null() {
        return 0;
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    n
}

/// Initialisiert einen rekursiven Mutex in `*slot` (gemeinsam für kernel32/msvcrt).
pub(crate) unsafe fn kernel32_init_cs(slot: &mut usize) {
    let mut cs = [0usize; 5];
    kernel32::init_critical_section(cs.as_mut_ptr());
    *slot = cs[0];
}
