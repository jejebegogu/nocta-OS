//! Schannel: TLS für Programme, die es Windows überlassen (D-075).
//!
//! Quellen: Microsoft-Dokumentation „Schannel“, „SCHANNEL_CRED“, „SCH_CREDENTIALS“,
//! „InitializeSecurityContext (Schannel)“, „EncryptMessage (Schannel)“, „DecryptMessage
//! (Schannel)“; RFC 5246 und RFC 8446.
//!
//! Protokoll und Verschlüsselung macht die Bibliothek rustls. Dieses Modul zerlegt den Strom in
//! TLS-Datensätze und übersetzt Zustände und Fehler; die Strukturen des Programms kennt nur
//! `secur32.rs`. Umgesetzt ist die Seite des Clients mit TLS 1.2 und 1.3. Server, eigene
//! Client-Zertifikate und ältere TLS-Fassungen fehlen (KI-PE-048).

use super::certchain::{self, ServerCheck};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::Resumption;
use rustls::crypto::{ring, verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::version::{TLS12, TLS13};
use rustls::{
    AlertDescription, CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, Error, ProtocolVersion, SignatureScheme,
};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const SEC_E_OK: u32 = 0;
pub const SEC_I_CONTINUE_NEEDED: u32 = 0x0009_0312;
pub const SEC_I_CONTEXT_EXPIRED: u32 = 0x0009_0317;
pub const SEC_I_RENEGOTIATE: u32 = 0x0009_0321;
pub const SEC_E_UNSUPPORTED_FUNCTION: u32 = 0x8009_0302;
pub const SEC_E_INTERNAL_ERROR: u32 = 0x8009_0304;
pub const SEC_E_INVALID_TOKEN: u32 = 0x8009_0308;
pub const SEC_E_MESSAGE_ALTERED: u32 = 0x8009_030F;
pub const SEC_E_OUT_OF_SEQUENCE: u32 = 0x8009_0310;
pub const SEC_E_INCOMPLETE_MESSAGE: u32 = 0x8009_0318;
pub const SEC_E_WRONG_PRINCIPAL: u32 = 0x8009_0322;
pub const SEC_E_UNTRUSTED_ROOT: u32 = 0x8009_0325;
const SEC_E_ILLEGAL_MESSAGE: u32 = 0x8009_0326;
pub const SEC_E_CERT_UNKNOWN: u32 = 0x8009_0327;
pub const SEC_E_CERT_EXPIRED: u32 = 0x8009_0328;
pub const SEC_E_ENCRYPT_FAILURE: u32 = 0x8009_0329;
const SEC_E_DECRYPT_FAILURE: u32 = 0x8009_0330;
pub const SEC_E_ALGORITHM_MISMATCH: u32 = 0x8009_0331;

/// Kopf eines TLS-Datensatzes: Art, Fassung, Länge
const HEAD: usize = 5;
/// Größte erlaubte Nutzlast eines Datensatzes
pub const MAX_MESSAGE: usize = 16384;

/// Was AcquireCredentialsHandle festlegt
#[derive(Clone, Copy, Debug, Default)]
pub struct Credentials {
    pub tls12: bool,
    pub tls13: bool,
    /// Das Programm prüft das Zertifikat selbst (SCH_CRED_MANUAL_CRED_VALIDATION)
    pub manual: bool,
    /// SCH_CRED_NO_SERVERNAME_CHECK
    pub any_name: bool,
    pub(super) check: ServerCheck,
}

/// Prüft das Zertifikat des Servers mit denselben Regeln wie crypt32 und merkt sich den
/// Windows-Fehler. Die Unterschrift im Verbindungsaufbau wird immer geprüft, auch wenn das
/// Programm das Zertifikat selbst beurteilt.
#[derive(Debug)]
struct Verifier {
    cred: Credentials,
    /// Name, für den das Zertifikat gelten muss; None: das Programm hat keinen genannt
    name: Option<String>,
    provider: Arc<CryptoProvider>,
    error: Arc<AtomicU32>,
}
impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if self.cred.manual {
            return Ok(ServerCertVerified::assertion());
        }
        let others: Vec<Vec<u8>> = others.iter().map(|c| c.to_vec()).collect();
        let name = self.name.as_deref().filter(|_| !self.cred.any_name);
        let code = if name.is_none() && !self.cred.any_name {
            SEC_E_WRONG_PRINCIPAL // ohne Namen ließe sich jedes gültige Zertifikat unterschieben
        } else {
            sspi_error(certchain::server_error(end, &others, name, self.cred.check))
        };
        if code == 0 {
            return Ok(ServerCertVerified::assertion());
        }
        self.error.store(code, Ordering::Relaxed);
        Err(Error::InvalidCertificate(match code {
            SEC_E_WRONG_PRINCIPAL => CertificateError::NotValidForName,
            SEC_E_UNTRUSTED_ROOT => CertificateError::UnknownIssuer,
            SEC_E_CERT_EXPIRED => CertificateError::Expired,
            _ => CertificateError::ApplicationVerificationFailure,
        }))
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Schannel meldet Zertifikatsfehler mit eigenen Zahlen, Sperrfehler mit denen von crypt32
fn sspi_error(cert_error: u32) -> u32 {
    match cert_error {
        certchain::CERT_E_EXPIRED => SEC_E_CERT_EXPIRED,
        certchain::CERT_E_UNTRUSTEDROOT | certchain::CERT_E_CHAINING => SEC_E_UNTRUSTED_ROOT,
        certchain::CERT_E_CN_NO_MATCH => SEC_E_WRONG_PRINCIPAL,
        certchain::CERT_E_REVOKED => 0x8009_2010, // CRYPT_E_REVOKED
        e if e == 0 || e >> 16 == 0x8009 => e,
        _ => SEC_E_CERT_UNKNOWN,
    }
}

fn tls_error(e: &Error) -> u32 {
    match e {
        Error::PeerIncompatible(_) => SEC_E_ALGORITHM_MISMATCH,
        Error::AlertReceived(AlertDescription::ProtocolVersion) => SEC_E_UNSUPPORTED_FUNCTION,
        Error::AlertReceived(_) => SEC_E_ILLEGAL_MESSAGE,
        Error::DecryptError => SEC_E_DECRYPT_FAILURE,
        Error::InvalidMessage(_) => SEC_E_INVALID_TOKEN,
        Error::InvalidCertificate(_) => SEC_E_CERT_UNKNOWN,
        _ => SEC_E_ILLEGAL_MESSAGE,
    }
}

/// Länge des ersten Datensatzes; Err(n): es fehlen (mindestens) n Bytes
fn record(b: &[u8]) -> Result<Result<usize, usize>, u32> {
    if b.first().is_some_and(|t| !(20..=23).contains(t)) || b.get(1).is_some_and(|v| *v != 3) {
        return Err(SEC_E_INVALID_TOKEN);
    }
    if b.len() < HEAD {
        return Ok(Err(HEAD - b.len()));
    }
    let n = HEAD + u16::from_be_bytes([b[3], b[4]]) as usize;
    Ok(if b.len() < n { Err(n - b.len()) } else { Ok(n) })
}

/// Ergebnis eines Schritts beim Verbindungsaufbau
pub struct Step {
    pub code: u32,
    /// So viele Bytes am Ende der Eingabe sind noch unbenutzt
    pub extra: usize,
    /// So viele Bytes fehlen bis zum nächsten vollständigen Datensatz
    pub missing: usize,
}

/// Ergebnis von DecryptMessage
pub enum Opened {
    /// Datensatz von `at` bis `end`, Klartext
    Data {
        at: usize,
        end: usize,
        text: Vec<u8>,
    },
    Incomplete(usize),
    /// Der Verbindungsaufbau will antworten: InitializeSecurityContext mit der ganzen Eingabe
    Renegotiate,
    Closed,
}

pub struct Session {
    conn: ClientConnection,
    error: Arc<AtomicU32>,
    /// Für den Partner bestimmt, vom Programm noch nicht abgeholt
    pub out: Vec<u8>,
    /// Schon verarbeitete Bytes am Anfang der Eingabe, die das Programm noch einmal schickt.
    /// Datensätze ohne Nutzdaten (Sitzungsscheine in TLS 1.3) kennt SSPI nicht; statt eines leeren
    /// Ergebnisses, das manche Programme für das Ende halten, gilt die Nachricht als unvollständig.
    done: usize,
    closing: bool,
}

/// Client für `target`; der Windows-Fehler eines abgelehnten Zertifikats steht danach in der Zahl
pub(super) fn client(cred: Credentials, target: Option<&str>, alpn: Vec<Vec<u8>>) -> Result<(ClientConnection, Arc<AtomicU32>), u32> {
    // Veraltet gemeldet, weil ring keinen quantensicheren Schlüsselaustausch kennt. aws-lc-rs
    // brächte ihn, aber auch eine zweite große C-Bibliothek (D-075).
    #[allow(deprecated)]
    let provider = Arc::new(ring::default_provider());
    let error = Arc::new(AtomicU32::new(0));
    let name = target.map(|t| t.trim_end_matches('.')).filter(|t| !t.is_empty());
    let server = name.and_then(|n| ServerName::try_from(n.to_string()).ok());
    let verifier = Verifier { cred, name: name.map(str::to_string), provider: provider.clone(), error: error.clone() };
    let versions: Vec<_> = [(cred.tls13, &TLS13), (cred.tls12, &TLS12)].iter().filter(|v| v.0).map(|v| v.1).collect();
    let config = ClientConfig::builder_with_provider(provider).with_protocol_versions(&versions);
    let mut config = config
        .map_err(|_| SEC_E_ALGORITHM_MISMATCH)?
        .dangerous() // heißt so, weil hier ein eigener Prüfer steht; er ruft certchain auf
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    // Wiederaufnahme würde die Zertifikatsprüfung überspringen
    config.resumption = Resumption::disabled();
    config.enable_sni = server.is_some();
    config.alpn_protocols = alpn;
    let server = server.unwrap_or(ServerName::try_from("unbenannt.invalid").expect("gültiger Name"));
    let conn = ClientConnection::new(Arc::new(config), server).map_err(|e| tls_error(&e))?;
    Ok((conn, error))
}

impl Session {
    pub fn new(cred: Credentials, target: Option<&str>, alpn: Vec<Vec<u8>>) -> Result<Session, u32> {
        let (conn, error) = client(cred, target, alpn)?;
        let mut s = Session { conn, error, out: Vec::new(), done: 0, closing: false };
        s.collect();
        Ok(s)
    }

    fn collect(&mut self) {
        while self.conn.wants_write() {
            if self.conn.write_tls(&mut self.out).is_err() {
                break; // in einen Vec zu schreiben scheitert nicht
            }
        }
    }

    /// Genau einen Datensatz verarbeiten
    fn feed(&mut self, mut record: &[u8]) -> Result<rustls::IoState, u32> {
        let mut state = None;
        while !record.is_empty() {
            self.conn.read_tls(&mut record).map_err(|_| SEC_E_INTERNAL_ERROR)?;
            let r = self.conn.process_new_packets();
            state = Some(r.map_err(|e| match self.error.load(Ordering::Relaxed) {
                0 => tls_error(&e),
                code => code,
            })?);
        }
        state.ok_or(SEC_E_INTERNAL_ERROR)
    }

    /// InitializeSecurityContext ab dem zweiten Aufruf. Antworten stehen danach in `out`, auch bei
    /// einem Fehler (dann ist es die Alarmmeldung für den Partner).
    pub fn step(&mut self, input: &[u8]) -> Step {
        let mut at = std::mem::take(&mut self.done).min(input.len());
        let fail = |code| Step { code, extra: 0, missing: 0 };
        if self.closing {
            return fail(SEC_E_OK);
        }
        let start = at;
        while self.conn.is_handshaking() {
            match record(&input[at..]) {
                Err(e) => return fail(e),
                Ok(Ok(n)) => {
                    let r = self.feed(&input[at..at + n]);
                    self.collect();
                    if let Err(e) = r {
                        return fail(e);
                    }
                    at += n;
                }
                Ok(Err(missing)) if at == start => return Step { code: SEC_E_INCOMPLETE_MESSAGE, extra: 0, missing },
                Ok(Err(_)) => return Step { code: SEC_I_CONTINUE_NEEDED, extra: input.len() - at, missing: 0 },
            }
        }
        Step { code: SEC_E_OK, extra: input.len() - at, missing: 0 }
    }

    pub fn ready(&self) -> bool {
        !self.conn.is_handshaking()
    }

    /// ApplyControlToken(SCHANNEL_SHUTDOWN): der nächste InitializeSecurityContext liefert den Abschied
    pub fn shutdown(&mut self) {
        self.conn.send_close_notify();
        self.collect();
        self.closing = true;
    }

    /// Bytes vor und nach der Nutzlast eines Datensatzes
    pub fn overhead(&self) -> (usize, usize) {
        use rustls::CipherSuite as C;
        if self.version() == 0x0304 {
            return (HEAD, 17); // Prüfsumme und die eigentliche Art des Datensatzes
        }
        match self.conn.negotiated_cipher_suite().map(|s| s.suite()) {
            Some(C::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256 | C::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256) => (HEAD, 16),
            _ => (HEAD + 8, 16), // AES-GCM schickt 8 Bytes Nonce mit
        }
    }

    pub fn seal(&mut self, text: &[u8]) -> Result<Vec<u8>, u32> {
        if text.len() > MAX_MESSAGE || !self.out.is_empty() || !self.ready() {
            return Err(SEC_E_ENCRYPT_FAILURE);
        }
        self.conn.writer().write_all(text).map_err(|_| SEC_E_ENCRYPT_FAILURE)?;
        self.collect();
        Ok(std::mem::take(&mut self.out))
    }

    pub fn open(&mut self, input: &[u8]) -> Result<Opened, u32> {
        if !self.ready() {
            return Err(SEC_E_OUT_OF_SEQUENCE);
        }
        let mut at = std::mem::take(&mut self.done).min(input.len());
        loop {
            let n = match record(&input[at..])? {
                Ok(n) => n,
                Err(missing) => {
                    self.done = at;
                    return Ok(Opened::Incomplete(missing));
                }
            };
            let state = self.feed(&input[at..at + n]);
            self.collect();
            let state = state.map_err(|e| if e == SEC_E_DECRYPT_FAILURE { SEC_E_MESSAGE_ALTERED } else { e })?;
            if state.plaintext_bytes_to_read() > 0 {
                let mut text = vec![0; state.plaintext_bytes_to_read()];
                self.conn.reader().read_exact(&mut text).map_err(|_| SEC_E_INTERNAL_ERROR)?;
                return Ok(Opened::Data { at, end: at + n, text });
            }
            if state.peer_has_closed() {
                return Ok(Opened::Closed);
            }
            at += n;
            // Die Antwort auf einen Schlüsselwechsel hebt rustls bis zum nächsten Schreiben auf.
            // Dort hätte sie keinen Platz: EncryptMessage liefert genau einen Datensatz.
            let _ = self.conn.writer().write(&[]);
            self.collect();
            if !self.out.is_empty() {
                self.done = at;
                return Ok(Opened::Renegotiate);
            }
        }
    }

    /// 0x0303 (TLS 1.2) oder 0x0304 (TLS 1.3), vor der Einigung 0
    pub fn version(&self) -> u16 {
        self.conn.protocol_version().map_or(0, |v: ProtocolVersion| v.into())
    }
    pub fn suite(&self) -> Option<rustls::SupportedCipherSuite> {
        self.conn.negotiated_cipher_suite()
    }
    /// Kurve des Schlüsselaustauschs: (Name, Bits)
    pub fn exchange(&self) -> (&'static str, u32) {
        use rustls::NamedGroup as G;
        match self.conn.negotiated_key_exchange_group().map(|g| g.name()) {
            Some(G::secp384r1) => ("ECDH_P384", 384),
            Some(G::secp256r1) => ("ECDH_P256", 256),
            _ => ("ECDH", 255),
        }
    }
    pub fn alpn(&self) -> Option<&[u8]> {
        self.conn.alpn_protocol()
    }
    /// Zertifikate des Servers, sein eigenes zuerst
    pub fn certificates(&self) -> Vec<Vec<u8>> {
        self.conn.peer_certificates().unwrap_or_default().iter().map(|c| c.to_vec()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datensaetze() {
        assert_eq!(record(&[]), Ok(Err(5)));
        assert_eq!(record(&[22, 3, 1, 0]), Ok(Err(1)));
        assert_eq!(record(&[22, 3, 3, 0, 2, 9]), Ok(Err(1)));
        assert_eq!(record(&[23, 3, 3, 0, 1, 9, 8]), Ok(Ok(6)));
        assert_eq!(record(b"HTTP/1.1"), Err(SEC_E_INVALID_TOKEN));
    }
}
