//! Kleiner HTTP-Server für die Tests von WinHTTP und WinINet, zugleich Proxy und WebSocket-Echo.

use sha1::{Digest, Sha1};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct WebServer {
    pub port: u16,
    /// angenommene Verbindungen
    pub connections: Arc<AtomicU32>,
}
impl WebServer {
    pub fn start() -> WebServer {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let connections = Arc::new(AtomicU32::new(0));
        let count = connections.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || serve(s, port));
            }
        });
        WebServer { port, connections }
    }
}
fn base64(b: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let v = c.iter().fold(0u32, |a, b| a << 8 | *b as u32) << (8 * (3 - c.len()));
        (0..4).for_each(|i| s.push(if i > c.len() { '=' } else { T[(v >> (18 - 6 * i) & 63) as usize] as char }));
    }
    s
}
/// Eine Verbindung bis zu ihrem Ende bedienen
fn serve(s: TcpStream, port: u16) -> Option<()> {
    let mut r = BufReader::new(s.try_clone().ok()?);
    let mut s = s;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let first = line.trim_end().to_string();
        let mut fields = Vec::new();
        loop {
            line.clear();
            r.read_line(&mut line).ok()?;
            match line.trim_end().split_once(": ") {
                Some((n, v)) => fields.push((n.to_string(), v.to_string())),
                None => break,
            }
        }
        let get = |n: &str| fields.iter().find(|f| f.0.eq_ignore_ascii_case(n)).map(|f| f.1.clone());
        let mut body = vec![0; get("Content-Length").and_then(|n| n.parse().ok()).unwrap_or(0)];
        r.read_exact(&mut body).ok()?;
        let mut words = first.split(' ');
        let (method, target) = (words.next()?, words.next()?);
        if method == "CONNECT" {
            s.write_all(b"HTTP/1.1 200 Durch\r\n\r\n").ok()?;
            let mut to = TcpStream::connect(target.replace("localhost", "127.0.0.1")).ok()?;
            let mut back = (to.try_clone().ok()?, s.try_clone().ok()?);
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut back.0, &mut back.1);
                let _ = back.1.shutdown(Shutdown::Both);
            });
            let _ = std::io::copy(&mut r, &mut to);
            let _ = to.shutdown(Shutdown::Both);
            return None;
        }
        let path = target.strip_prefix("http://").map_or(target, |t| &t[t.find('/').unwrap_or(t.len())..]);
        let mut send = |status: &str, more: &str, body: &[u8]| {
            let head = format!("HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n{more}\r\n", body.len());
            s.write_all(&[head.as_bytes(), body].concat()).ok()
        };
        match path.split('?').next()? {
            // Was ankam: erste Zeile, ausgewählte Felder, Inhalt
            "/echo" => {
                let shown =
                    ["User-Agent", "Accept", "Referer", "Content-Type", "Cookie", "X-Eins", "X-Zwei", "X-Drei", "Proxy-Authorization"];
                let all = shown.iter().filter_map(|n| get(n).map(|v| format!("|{n}={v}"))).collect::<String>();
                let first = first.replace(&format!(":{port}"), ":PORT");
                send("200 OK", "", format!("{first}{all}|{}", String::from_utf8_lossy(&body)).as_bytes())?
            }
            "/stuecke" => {
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n4;x=y\r\neins\r\nA\r\n und ";
                s.write_all(head.as_bytes()).ok()?;
                std::thread::sleep(Duration::from_millis(60));
                s.write_all(b"zwei!\r\n0\r\nNach: spann\r\n\r\n").ok()?
            }
            "/schluss" => {
                s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\n\r\nbis zum Ende").ok()?;
                let _ = s.shutdown(Shutdown::Both);
                return None;
            }
            "/hin" => send("302 Found", "Location: /echo?da=1\r\nSet-Cookie: keks=krumm; Path=/\r\n", b"dort")?,
            "/kreis" => send("302 Found", "Location: kreis\r\n", b"")?,
            "/kopf" => send("200 Alles gut", "X-Mehr: eins\r\nx-mehr: zwei\r\nLast-Modified: Sun, 06 Nov 1994 08:49:37 GMT\r\n", b"")?,
            "/gzip" | "/gzip-laenge" => {
                let mut gz = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 3];
                gz.extend(miniz_oxide::deflate::compress_to_vec(&b"klein ".repeat(5), 6));
                gz.extend([0; 8]);
                match get("Accept-Encoding") {
                    Some(_) if path == "/gzip" => send("200 OK", "Content-Encoding: gzip\r\n", &gz)?,
                    Some(a) => send("200 OK", "", a.as_bytes())?,
                    None => send("200 OK", "", b"ungepackt")?,
                }
            }
            "/geheim" if get("Authorization") == Some(format!("Basic {}", base64(b"ich:pass:wort"))) => send("200 OK", "", b"herein")?,
            "/geheim" => send("401 Halt", "WWW-Authenticate: Basic realm=\"x\"\r\n", b"wer da")?,
            "/langsam" => {
                std::thread::sleep(Duration::from_secs(3));
                send("200 OK", "", b"endlich")?
            }
            "/kaputt" => {
                s.write_all(b"Quatsch\r\n\r\n").ok()?;
                return None;
            }
            "/abgerissen" => {
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 50\r\n\r\nnur das").ok()?;
                return None;
            }
            "/ws" => {
                let key = get("Sec-WebSocket-Key")? + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
                let accept = base64(&Sha1::digest(key));
                let head =
                    format!("HTTP/1.1 101 Wechsel\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
                s.write_all(head.as_bytes()).ok()?;
                return echo(&mut r, &mut s);
            }
            _ => send("404 Fehlt", "", b"")?,
        }
    }
}
/// WebSocket: Nachrichten zurückschicken, vorher jedes Mal ein Ping
fn echo(r: &mut impl Read, s: &mut TcpStream) -> Option<()> {
    let mut message = Vec::new();
    let mut kind = 0;
    loop {
        let mut h = [0u8; 2];
        r.read_exact(&mut h).ok()?;
        assert!(h[1] & 0x80 != 0, "der Client muss maskieren");
        let mut size = |n: usize| {
            let mut b = [0u8; 8];
            r.read_exact(&mut b[8 - n..]).ok().map(|()| u64::from_be_bytes(b))
        };
        let n = match h[1] & 0x7F {
            126 => size(2)?,
            127 => size(8)?,
            n => n as u64,
        };
        let mut mask = [0u8; 4];
        r.read_exact(&mut mask).ok()?;
        let mut data = vec![0; n as usize];
        r.read_exact(&mut data).ok()?;
        data.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
        match h[0] & 15 {
            8 => return s.write_all(&[&[0x88, data.len() as u8][..], &data].concat()).ok(),
            10 => continue,
            op => kind = if op == 0 { kind } else { op },
        }
        message.extend(data);
        if h[0] & 0x80 != 0 {
            let mut f = vec![0x89, 1, b'?', 0x80 | kind];
            match message.len() {
                n @ 0..=125 => f.push(n as u8),
                n @ 126..=65535 => f.extend([&[126][..], &(n as u16).to_be_bytes()].concat()),
                n => f.extend([&[127][..], &(n as u64).to_be_bytes()].concat()),
            }
            f.append(&mut message);
            s.write_all(&f).ok()?;
        }
    }
}
