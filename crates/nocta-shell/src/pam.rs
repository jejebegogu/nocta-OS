//! Minimale PAM-Anbindung (libpam, nur Authentifizierung) für den Sperrbildschirm.
//! Eigene FFI statt pam-sys, damit der Build kein libclang/bindgen braucht.
//! Dienst: `/etc/pam.d/nocta-lock` (system/overlay).

use std::ffi::{c_char, c_int, c_void, CStr, CString};

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_CONV_ERR: c_int = 19;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int,
    appdata_ptr: *mut c_void,
}

#[link(name = "pam")]
extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const PamConv, pamh: *mut *mut c_void) -> c_int;
    fn pam_authenticate(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(pamh: *mut c_void, status: c_int) -> c_int;
}

extern "C" {
    fn calloc(n: usize, size: usize) -> *mut c_void;
    fn strdup(s: *const c_char) -> *mut c_char;
}

/// Gesprächsfunktion: beantwortet Passwort-Abfragen mit dem übergebenen Passwort.
extern "C" fn conversation(num: c_int, msg: *mut *const PamMessage, resp: *mut *mut PamResponse, data: *mut c_void) -> c_int {
    if num <= 0 || msg.is_null() || resp.is_null() || data.is_null() {
        return PAM_CONV_ERR;
    }
    // SAFETY: PAM übergibt `num` gültige Nachrichtenzeiger; die Antworten müssen mit malloc/calloc
    // angelegt werden, weil PAM sie mit free() freigibt. `data` ist unser CString-Zeiger.
    unsafe {
        let out = calloc(num as usize, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
        if out.is_null() {
            return PAM_BUF_ERR;
        }
        let pw = data as *const c_char;
        for i in 0..num as isize {
            let m = *msg.offset(i);
            let style = if m.is_null() { 0 } else { (*m).msg_style };
            if style == PAM_PROMPT_ECHO_OFF || style == PAM_PROMPT_ECHO_ON {
                (*out.offset(i)).resp = strdup(pw);
            }
        }
        *resp = out;
    }
    PAM_SUCCESS
}

#[derive(Debug, PartialEq, Eq)]
pub enum AuthError {
    /// Falsches Passwort oder Konto gesperrt (PAM-Code)
    Denied(i32),
    /// PAM nicht nutzbar (Dienst fehlt, Speicher, …)
    System(String),
}

/// Prüft das Passwort von `user` über den PAM-Dienst `service`. Das Passwort wird nach der
/// Prüfung im eigenen Puffer überschrieben.
pub fn authenticate(service: &str, user: &str, password: &str) -> Result<(), AuthError> {
    let service = CString::new(service).map_err(|e| AuthError::System(e.to_string()))?;
    let user = CString::new(user).map_err(|e| AuthError::System(e.to_string()))?;
    let pw = CString::new(password).map_err(|_| AuthError::Denied(7))?;
    let conv = PamConv { conv: conversation, appdata_ptr: pw.as_ptr() as *mut c_void };
    let mut h: *mut c_void = std::ptr::null_mut();
    // SAFETY: Alle Zeiger leben bis pam_end; PAM ruft `conversation` nur in diesem Zeitraum.
    let rc = unsafe {
        let rc = pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut h);
        if rc != PAM_SUCCESS {
            return Err(AuthError::System(format!("pam_start: {rc}")));
        }
        let mut rc = pam_authenticate(h, 0);
        if rc == PAM_SUCCESS {
            rc = pam_acct_mgmt(h, 0);
        }
        if rc == PAM_SUCCESS {
            pam_setcred(h, 0x0008); // PAM_REFRESH_CRED: Tickets/Schlüsselbund auffrischen
        }
        pam_end(h, rc);
        rc
    };
    // Passwort im Speicher überschreiben
    let mut bytes = pw.into_bytes();
    bytes.iter_mut().for_each(|b| *b = 0);
    std::hint::black_box(&bytes);
    if rc == PAM_SUCCESS {
        Ok(())
    } else {
        Err(AuthError::Denied(rc))
    }
}

/// Name des angemeldeten Benutzers (aus der Passwortdatenbank, nicht aus $USER).
pub fn current_user() -> Option<String> {
    extern "C" {
        fn getuid() -> u32;
        fn getpwuid(uid: u32) -> *const Passwd;
    }
    #[repr(C)]
    struct Passwd {
        pw_name: *const c_char,
    }
    // SAFETY: getpwuid liefert einen Zeiger auf statischen Speicher; wir kopieren sofort.
    unsafe {
        let p = getpwuid(getuid());
        if p.is_null() || (*p).pw_name.is_null() {
            return None;
        }
        Some(CStr::from_ptr((*p).pw_name).to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_service_or_wrong_password_is_rejected() {
        // Ohne gültige Zugangsdaten darf nie Erfolg herauskommen.
        let r = authenticate("nocta-lock-test-gibts-nicht", "niemand-xyz", "falsch");
        assert!(r.is_err(), "{r:?}");
        assert!(current_user().is_some());
    }

    /// Echte Prüfung mit Testkonto: NOCTA_PAM_USER / NOCTA_PAM_PASS setzen, `--ignored` ausführen.
    #[test]
    #[ignore]
    fn real_account_accepts_right_and_rejects_wrong_password() {
        let (u, p) = (std::env::var("NOCTA_PAM_USER").unwrap(), std::env::var("NOCTA_PAM_PASS").unwrap());
        assert_eq!(authenticate("nocta-lock", &u, &p), Ok(()));
        assert!(matches!(authenticate("nocta-lock", &u, "falsch"), Err(AuthError::Denied(_))));
    }
}
