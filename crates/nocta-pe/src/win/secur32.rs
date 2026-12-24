#![allow(non_snake_case)]
//! secur32.dll (SSPI): ohne Sicherheitspakete.
//!
//! Quellen: Microsoft-Dokumentation „InitSecurityInterfaceW“, „SecurityFunctionTableW“,
//! „QuerySecurityPackageInfoW“. Programme holen beim Start die Funktionstabelle und fragen dann,
//! welche Pakete (NTLM, Kerberos, Schannel) da sind. nocta-pe hat keine: Jede Abfrage meldet
//! SEC_E_SECPKG_NOT_FOUND, alles andere SEC_E_UNSUPPORTED_FUNCTION (KI-PE-048). Programme mit
//! eigener Verschlüsselung (OpenSSL) laufen damit; solche, die Schannel brauchen, sagen es klar.

use crate::wow;

const SEC_E_SECPKG_NOT_FOUND: u32 = 0x8009_0305;
const SEC_E_UNSUPPORTED_FUNCTION: u32 = 0x8009_0302;

extern "win64" fn QuerySecurityPackageInfoW(_name: usize, _out: usize) -> u32 {
    SEC_E_SECPKG_NOT_FOUND
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn AcquireCredentialsHandleW(
    _principal: usize,
    _package: usize,
    _use: u32,
    _logon: usize,
    _auth: usize,
    _get_key: usize,
    _arg: usize,
    _cred: usize,
    _expiry: usize,
) -> u32 {
    SEC_E_SECPKG_NOT_FOUND
}
unsafe extern "win64" fn EnumerateSecurityPackagesW(count: *mut u32, out: *mut u8) -> u32 {
    if !count.is_null() {
        count.write_unaligned(0);
    }
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    0
}
/// Speicher vergibt dieses Modul nie, freizugeben ist also höchstens NULL
extern "win64" fn FreeContextBuffer(_p: usize) -> u32 {
    0
}

/// Platzhalter je Argumentzahl: 32-Bit-Programme brauchen die richtige Stapelgröße
macro_rules! unsupported {
    ($($n:ident($($a:ident),*)),* $(,)?) => { $(extern "win64" fn $n($($a: usize),*) -> u32 { SEC_E_UNSUPPORTED_FUNCTION })* };
}
unsupported![
    sspi1(_a),
    sspi2(_a, _b),
    sspi3(_a, _b, _c),
    sspi4(_a, _b, _c, _d),
    sspi6(_a, _b, _c, _d, _e, _f),
    sspi9(_a, _b, _c, _d, _e, _f, _g, _h, _i),
    sspi12(_a, _b, _c, _d, _e, _f, _g, _h, _i, _j, _k, _l),
];

const ARGS: &[u8] = b"wwwwwwwwwwww";

/// SecurityFunctionTableW, Version 1: (Funktion, Argumentzahl) in der Reihenfolge der Felder
fn table() -> usize {
    static T: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *T.get_or_init(|| {
        let f: [(usize, usize); 27] = [
            (EnumerateSecurityPackagesW as *const () as usize, 2),
            (sspi4 as *const () as usize, 4), // QueryCredentialsAttributesW
            (AcquireCredentialsHandleW as *const () as usize, 9),
            (sspi1 as *const () as usize, 1), // FreeCredentialsHandle
            (0, 0),
            (sspi12 as *const () as usize, 12), // InitializeSecurityContextW
            (sspi9 as *const () as usize, 9),   // AcceptSecurityContext
            (sspi2 as *const () as usize, 2),   // CompleteAuthToken
            (sspi1 as *const () as usize, 1),   // DeleteSecurityContext
            (sspi2 as *const () as usize, 2),   // ApplyControlToken
            (sspi3 as *const () as usize, 3),   // QueryContextAttributesW
            (sspi1 as *const () as usize, 1),   // ImpersonateSecurityContext
            (sspi1 as *const () as usize, 1),   // RevertSecurityContext
            (sspi4 as *const () as usize, 4),   // MakeSignature
            (sspi4 as *const () as usize, 4),   // VerifySignature
            (FreeContextBuffer as *const () as usize, 1),
            (QuerySecurityPackageInfoW as *const () as usize, 2),
            (0, 0),
            (0, 0),
            (sspi4 as *const () as usize, 4), // ExportSecurityContext
            (sspi4 as *const () as usize, 4), // ImportSecurityContextW
            (0, 0),                           // AddCredentialsW
            (0, 0),
            (sspi2 as *const () as usize, 2), // QuerySecurityContextToken
            (sspi4 as *const () as usize, 4), // EncryptMessage
            (sspi4 as *const () as usize, 4), // DecryptMessage
            (sspi6 as *const () as usize, 6), // SetContextAttributesW
        ];
        let ps = wow::ptr_size();
        let b = Box::leak(vec![0u64; f.len() + 1].into_boxed_slice()).as_mut_ptr() as *mut u8;
        // SAFETY: eigener Block mit Platz für alle Felder
        unsafe {
            (b as *mut u32).write_unaligned(1); // dwVersion
            for (i, (p, n)) in f.into_iter().enumerate() {
                let v = if p == 0 { 0 } else { wow::proc_for_app(p, &ARGS[..n]) };
                wow::put_ptr(b.add((i + 1) * ps), v);
            }
        }
        b as usize
    })
}
extern "win64" fn InitSecurityInterfaceW() -> usize {
    table()
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v =
        t![InitSecurityInterfaceW, QuerySecurityPackageInfoW, AcquireCredentialsHandleW, EnumerateSecurityPackagesW, FreeContextBuffer];
    // Die A-Fassungen unterscheiden sich nur in Zeichenketten, die hier niemand liest
    v.push(("InitSecurityInterfaceA", InitSecurityInterfaceW as *const () as usize));
    v.push(("QuerySecurityPackageInfoA", QuerySecurityPackageInfoW as *const () as usize));
    v
}
