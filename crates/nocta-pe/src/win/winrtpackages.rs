//! `Windows.Management.Deployment.PackageManager`: Auskunft über eingerichtete MSIX-Pakete.
//!
//! Quellen: Microsoft-Dokumentation der Klasse, von `IIterable<T>` und `IIterator<T>`; Reihenfolge der
//! Methoden und Kennungen aus den Windows-Metadaten von Microsoft. Die Kennungen von `IIterable<Package>`
//! und `IIterator<Package>` sind nach „The Windows Runtime (WinRT) type system“ berechnet.
//!
//! Nocta führt keine Paketliste wie Windows (siehe auch `GetPackagesByPackageFamily`): Alle Suchen finden
//! nichts, und was ein bestimmtes Paket braucht, meldet, dass es fehlt. Pakete einrichten kann die Klasse
//! nicht (KI-PE-053).

use super::gfx::com::*;
use super::hstring;
use super::winrtclass::{iids, trust, IAGILE, IFACTORY, IINSPECTABLE};

/// HRESULT_FROM_WIN32(ERROR_INSTALL_PACKAGE_NOT_FOUND)
const NOT_FOUND: HResult = 0x8007_3CF1_u32 as i32;
const E_BOUNDS: HResult = 0x8000_000B_u32 as i32;
const NAME: &str = "Windows.Management.Deployment.PackageManager";
const IMANAGER: Iid = guid(0x9a7d_4b65, 0x5e8f, 0x4fc7, 0xa2e5_7f69_25cb_8b53);
const IITERABLE: Iid = guid(0x69ad_6aa7, 0x0c49, 0x5f27, 0xa5eb_ef4d_5946_7b6d);
const IITERATOR: Iid = guid(0x0217_f069, 0x025c, 0x5ee6, 0xa87f_e782_e3b6_23ae);

pub(super) struct Managers;
impl Class for Managers {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static ALL: [&Interface; 1] = [&FACTORY];
        &ALL
    }
}
interface!(FACTORY, [IFACTORY, IINSPECTABLE, IAGILE], {
    iids => b"www", manager_name => b"ww", trust => b"ww", activate => b"ww",
});
unsafe extern "win64" fn manager_name(_: usize, out: *mut u8) -> HResult {
    hstring::give(NAME, out)
}
unsafe extern "win64" fn activate(_: usize, out: *mut u8) -> HResult {
    give(out, Manager)
}

struct Manager;
impl Class for Manager {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static ALL: [&Interface; 1] = [&MANAGER];
        &ALL
    }
}
interface!(MANAGER, [IMANAGER, IINSPECTABLE, IAGILE], {
    iids => b"www", manager_name => b"ww", trust => b"ww",
    install => b"wwwww",              // AddPackageAsync
    install => b"wwwww",              // UpdatePackageAsync
    missing_one => b"www",            // RemovePackageAsync
    stage => b"wwww",                 // StagePackageAsync
    install => b"wwwww",              // RegisterPackageAsync
    find_all => b"ww",                // FindPackages
    find_one => b"www",               // FindPackagesByUserSecurityId
    find_two => b"wwww",              // FindPackagesByNamePublisher
    find_three => b"wwwww",           // FindPackagesByUserSecurityIdNamePublisher
    missing_one => b"www",            // FindUsers
    set_state => b"www",              // SetPackageState
    no_package_one => b"www",         // FindPackageByPackageFullName
    missing_two => b"wwww",           // CleanupPackageForUserAsync
    find_one => b"www",               // FindPackagesByPackageFamilyName
    find_two => b"wwww",              // FindPackagesByUserSecurityIdPackageFamilyName
    no_package_two => b"wwww",        // FindPackageByUserSecurityIdPackageFullName
});
unsafe extern "win64" fn install(_: usize, _: usize, _: usize, _: u32, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn stage(_: usize, _: usize, _: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn set_state(_: usize, _: usize, _: u32) -> HResult {
    NOT_FOUND
}
unsafe extern "win64" fn missing_one(_: usize, _: usize, out: *mut u8) -> HResult {
    fail(out, NOT_FOUND)
}
unsafe extern "win64" fn missing_two(_: usize, _: usize, _: usize, out: *mut u8) -> HResult {
    fail(out, NOT_FOUND)
}
/// Ein einzelnes Paket, das es nicht gibt: laut Dokumentation NULL, kein Fehler
unsafe extern "win64" fn no_package_one(_: usize, _: usize, out: *mut u8) -> HResult {
    fail(out, if out.is_null() { E_POINTER } else { S_OK })
}
unsafe extern "win64" fn no_package_two(_: usize, _: usize, _: usize, out: *mut u8) -> HResult {
    no_package_one(0, 0, out)
}
unsafe extern "win64" fn find_all(_: usize, out: *mut u8) -> HResult {
    give(out, Nothing)
}
unsafe extern "win64" fn find_one(_: usize, _: usize, out: *mut u8) -> HResult {
    give(out, Nothing)
}
unsafe extern "win64" fn find_two(_: usize, _: usize, _: usize, out: *mut u8) -> HResult {
    give(out, Nothing)
}
unsafe extern "win64" fn find_three(_: usize, _: usize, _: usize, _: usize, out: *mut u8) -> HResult {
    give(out, Nothing)
}

/// Leere Paketliste
struct Nothing;
impl Class for Nothing {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static ALL: [&Interface; 1] = [&ITERABLE];
        &ALL
    }
}
interface!(ITERABLE, [IITERABLE, IINSPECTABLE, IAGILE], {
    iids => b"www", iterable_name => b"ww", trust => b"ww", first => b"ww",
});
unsafe extern "win64" fn iterable_name(_: usize, out: *mut u8) -> HResult {
    hstring::give("Windows.Foundation.Collections.IIterable`1<Windows.ApplicationModel.Package>", out)
}
unsafe extern "win64" fn first(_: usize, out: *mut u8) -> HResult {
    give(out, End)
}

/// Zeiger hinter dem letzten Eintrag
struct End;
impl Class for End {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static ALL: [&Interface; 1] = [&ITERATOR];
        &ALL
    }
}
interface!(ITERATOR, [IITERATOR, IINSPECTABLE, IAGILE], {
    iids => b"www", iterator_name => b"ww", trust => b"ww",
    current => b"ww", at_end => b"ww", at_end => b"ww", many => b"wwww",
});
unsafe extern "win64" fn iterator_name(_: usize, out: *mut u8) -> HResult {
    hstring::give("Windows.Foundation.Collections.IIterator`1<Windows.ApplicationModel.Package>", out)
}
unsafe extern "win64" fn current(_: usize, out: *mut u8) -> HResult {
    fail(out, E_BOUNDS)
}
/// HasCurrent und MoveNext
unsafe extern "win64" fn at_end(_: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    *out = 0;
    S_OK
}
unsafe extern "win64" fn many(_: usize, _: u32, _: usize, n: *mut u32) -> HResult {
    if n.is_null() {
        return E_POINTER;
    }
    n.write_unaligned(0);
    S_OK
}
