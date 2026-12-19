//! wintrust.dll: Authenticode-Prüfung.
//!
//! nocta-pe hat keinen Windows-Zertifikatsspeicher mit vertrauenswürdigen Wurzeln. Eine
//! Signatur lässt sich daher nicht ehrlich als gültig bestätigen. WinVerifyTrust meldet
//! TRUST_E_PROVIDER_UNKNOWN („Prüfanbieter nicht verfügbar“) statt Erfolg oder einer
//! erfundenen Signaturaussage (KI-PE-022).

#![allow(non_snake_case)]

const TRUST_E_PROVIDER_UNKNOWN: u32 = 0x800B_0001;

extern "win64" fn WinVerifyTrust(_hwnd: usize, _action: usize, _data: usize) -> u32 {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| eprintln!("nocta-pe: WinVerifyTrust: Authenticode-Signaturen werden nicht geprüft (TRUST_E_PROVIDER_UNKNOWN)"));
    TRUST_E_PROVIDER_UNKNOWN
}

pub fn wintrust_exports() -> super::ExportTable {
    vec![("WinVerifyTrust", WinVerifyTrust as *const () as usize)]
}
