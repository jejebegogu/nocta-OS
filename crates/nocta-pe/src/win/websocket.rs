//! WebSocket (RFC 6455) auf einer Verbindung, die ein Abruf hinterlassen hat.
//!
//! Senden und Empfangen laufen nebeneinander: Der Empfänger wartet, ohne die Verbindung festzuhalten.
//! Erweiterungen wie permessage-deflate bieten wir nicht an.

use super::http::{Connection, Fault, CANCELLED, CONNECTION, INVALID_RESPONSE};
use sha1::{Digest, Sha1};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Arten wie WINHTTP_WEB_SOCKET_BUFFER_TYPE; Stücke einer Nachricht haben die nächstgrößere Zahl
const BINARY: u32 = 0;
const TEXT: u32 = 2;
const CLOSE: u32 = 4;
const ERROR_INVALID_OPERATION: Fault = 4317;
/// So lange wartet `close` auf den Abschied der Gegenseite
const FAREWELL: Duration = Duration::from_secs(10);

/// Schlüssel für die Anfrage: 16 zufällige Bytes
pub(super) fn key() -> Option<String> {
    let mut b = [0u8; 16];
    super::capi::random(&mut b).then(|| code(&b))
}
fn code(b: &[u8]) -> String {
    super::crypt32::b64_encode(b).split_whitespace().collect()
}
/// Was der Server auf diesen Schlüssel antworten muss
pub(super) fn accept(key: &str) -> String {
    code(&Sha1::digest(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11")))
}

/// Laufendes Datenstück
#[derive(Default)]
struct Incoming {
    kind: u32,
    left: u64,
    /// letztes Stück der Nachricht
    last: bool,
    open: bool,
}
pub(super) struct Socket {
    conn: Mutex<Connection>,
    fd: i32,
    incoming: Mutex<Incoming>,
    /// Eine angefangene Nachricht aus mehreren Stücken wird gerade gesendet
    sending: Mutex<bool>,
    said: AtomicBool,
    heard: Mutex<Option<(u16, Vec<u8>)>>,
    stop: AtomicBool,
}
impl Socket {
    pub fn new(conn: Connection) -> Socket {
        let fd = conn.fd();
        Socket {
            conn: Mutex::new(conn),
            fd,
            incoming: Mutex::default(),
            sending: Mutex::new(false),
            said: AtomicBool::new(false),
            heard: Mutex::new(None),
            stop: AtomicBool::new(false),
        }
    }
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // SAFETY: Der Deskriptor lebt so lange wie `conn`. Damit wacht ein wartender Empfänger auf.
        unsafe { libc::shutdown(self.fd, libc::SHUT_RDWR) };
    }
    /// Status und Grund aus dem Abschied der Gegenseite
    pub fn farewell(&self) -> Option<(u16, Vec<u8>)> {
        self.heard.lock().unwrap().clone()
    }
    fn frame(&self, op: u8, last: bool, data: &[u8]) -> Result<(), Fault> {
        let mut mask = [0u8; 4];
        if !super::capi::random(&mut mask) {
            return Err(CONNECTION);
        }
        let mut f = vec![op | if last { 0x80 } else { 0 }];
        match data.len() {
            n @ 0..=125 => f.push(0x80 | n as u8),
            n @ 126..=65535 => {
                f.push(0x80 | 126);
                f.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                f.push(0x80 | 127);
                f.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        f.extend_from_slice(&mask);
        f.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.conn.lock().unwrap().write(&f)
    }
    pub fn send(&self, kind: u32, data: &[u8]) -> Result<(), Fault> {
        if self.said.load(Ordering::SeqCst) {
            return Err(ERROR_INVALID_OPERATION);
        }
        let mut middle = self.sending.lock().unwrap();
        let op = match kind {
            _ if *middle => 0,
            BINARY | 1 => 2,
            _ => 1,
        };
        *middle = kind % 2 == 1;
        self.frame(op, !*middle, data)
    }
    /// Mindestens `n` Bytes liegen bereit; `until` begrenzt das Warten
    fn need(&self, n: usize, until: Option<Instant>) -> Result<(), Fault> {
        loop {
            {
                let mut c = self.conn.lock().unwrap();
                if c.ahead.len() >= n {
                    return Ok(());
                }
                if c.pending() {
                    if c.more()? == 0 {
                        return Err(if self.stop.load(Ordering::SeqCst) { CANCELLED } else { CONNECTION });
                    }
                    continue;
                }
            }
            let wait = until.map_or(-1, |u| u.saturating_duration_since(Instant::now()).as_millis() as i32);
            let mut p = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: ein gültiger Eintrag
            if unsafe { libc::poll(&mut p, 1, wait) } == 0 {
                return Err(super::http::TIMEOUT);
            }
            if self.stop.load(Ordering::SeqCst) {
                return Err(CANCELLED);
            }
        }
    }
    fn take(&self, n: usize, until: Option<Instant>) -> Result<Vec<u8>, Fault> {
        self.need(n, until)?;
        Ok(self.conn.lock().unwrap().ahead.drain(..n).collect())
    }
    /// Nächste Daten: Anzahl und Art. Meldungen zwischendurch (Ping) beantworten wir selbst.
    pub fn receive(&self, buf: &mut [u8]) -> Result<(usize, u32), Fault> {
        self.receive_until(buf, None)
    }
    fn receive_until(&self, buf: &mut [u8], until: Option<Instant>) -> Result<(usize, u32), Fault> {
        if self.heard.lock().unwrap().is_some() {
            return Err(ERROR_INVALID_OPERATION);
        }
        let mut f = self.incoming.lock().unwrap();
        while !f.open {
            let h = self.take(2, until)?;
            let (op, last, masked) = (h[0] & 15, h[0] & 0x80 != 0, h[1] & 0x80 != 0);
            let n = match h[1] & 0x7F {
                126 => self.take(2, until)?.iter().fold(0, |a, b| a << 8 | *b as u64),
                127 => self.take(8, until)?.iter().fold(0, |a, b| a << 8 | *b as u64),
                n => n as u64,
            };
            // Der Server maskiert nicht, und reservierte Bits gehören zu Erweiterungen
            if h[0] & 0x70 != 0 || masked || (op >= 8 && (n > 125 || !last)) {
                return Err(INVALID_RESPONSE);
            }
            match op {
                0..=2 => {
                    let kind = match op {
                        0 => f.kind,
                        1 => TEXT,
                        _ => BINARY,
                    };
                    *f = Incoming { kind, left: n, last, open: true };
                }
                8 => {
                    let b = self.take(n as usize, until)?;
                    let code = if b.len() >= 2 { u16::from_be_bytes([b[0], b[1]]) } else { 1005 };
                    *self.heard.lock().unwrap() = Some((code, b.get(2..).unwrap_or(&[]).to_vec()));
                    return Ok((0, CLOSE));
                }
                9 => {
                    let b = self.take(n as usize, until)?;
                    self.frame(10, true, &b)?;
                }
                10 => drop(self.take(n as usize, until)?),
                _ => return Err(INVALID_RESPONSE),
            }
        }
        let mut got = 0;
        if f.left > 0 {
            self.need(1, until)?;
            let mut c = self.conn.lock().unwrap();
            got = buf.len().min(c.ahead.len()).min(f.left.min(usize::MAX as u64) as usize);
            buf[..got].copy_from_slice(&c.ahead[..got]);
            c.ahead.drain(..got);
            f.left -= got as u64;
        }
        f.open = f.left > 0;
        let whole = !f.open && f.last;
        Ok((got, f.kind + !whole as u32))
    }
    pub fn shutdown(&self, status: u16, why: &[u8]) -> Result<(), Fault> {
        if self.said.swap(true, Ordering::SeqCst) {
            return Err(ERROR_INVALID_OPERATION);
        }
        // 1005: kein Status, der darf nicht verschickt werden
        let data = if status == 1005 { Vec::new() } else { [&status.to_be_bytes(), why].concat() };
        self.frame(8, true, &data)
    }
    pub fn close(&self, status: u16, why: &[u8]) -> Result<(), Fault> {
        if !self.said.load(Ordering::SeqCst) {
            self.shutdown(status, why)?;
        }
        let until = Some(Instant::now() + FAREWELL);
        let mut rest = [0u8; 4096];
        while self.farewell().is_none() {
            self.receive_until(&mut rest, until)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn schluessel() {
        // Beispiel aus RFC 6455, Abschnitt 1.3
        assert_eq!(super::accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }
}
