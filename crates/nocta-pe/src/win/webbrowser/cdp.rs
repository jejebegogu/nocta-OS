//! Chromium ohne Fenster als Motor der eingebetteten Browser-Komponente.
//!
//! Quellen: „Chrome DevTools Protocol“ (Page, Fetch, Input, Target, Emulation, Runtime) und Chromiums Schalter
//! `--remote-debugging-pipe`: Befehle kommen auf Deskriptor 3 an, Antworten gehen über Deskriptor 4, beides JSON mit einem
//! Nullbyte am Ende. Es gibt keinen Netzwerkanschluss, den ein anderes Programm ansprechen könnte, und Chromium endet, sobald
//! die Leitung zugeht.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// Was die Seite meldet. Alles kommt aus dem Lesefaden und darf ihn nicht aufhalten.
pub enum Event {
    /// Neues Bild: Breite, Höhe, Pixel als 0xFFRRGGBB
    Frame(i32, i32, Vec<u32>),
    /// Eine Seite soll geladen werden; wartet auf [`Browser::decide`]
    Navigating {
        request: String,
        url: String,
        main: bool,
    },
    /// Die Seite steht, der Inhalt lädt noch
    Navigated {
        url: String,
        main: bool,
    },
    Failed {
        url: String,
        code: i32,
    },
    Loaded,
    Title(String),
    /// Die Seite ruft `window.external`; wartet auf [`Browser::answer`]
    External(Value),
    /// alert, confirm, prompt: wartet auf [`Browser::answer`]
    Dialog {
        kind: String,
        text: String,
    },
    /// Die Seite will ein neues Fenster
    Popup(String),
    /// Die Seite schließt sich selbst (window.close)
    CloseRequest,
    /// Chromium ist weg
    Gone,
}

/// Woran [`Event::External`] einen Aufruf von `window.external` erkennt; je Sitzung zufällig, damit eine Seite ihn nicht fälscht
fn marker() -> String {
    let mut b = [0u8; 12];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// `window.external`: Jeder Zugriff hält die Seite an, bis das Windows-Programm geantwortet hat. Dafür dient `prompt`, der
/// einzige Aufruf, auf dessen Antwort JavaScript wartet.
fn external_script(marker: &str) -> String {
    r#"(() => {
  const ask = window.prompt.bind(window), parse = JSON.parse, text = JSON.stringify;
  const send = (what, name, args) => {
    const r = parse(ask("MARKER" + text({ what, name, args })) || "{}");
    if (r.error) throw new Error(r.error);
    return r;
  };
  const known = {};
  const has = (name) => typeof name === "string" && (known[name] ??= send("has", name, []).value === true);
  const get = (name) => send("get", name, []).value;
  const target = Object.create(null);
  const external = new Proxy(target, {
    has: (_, name) => has(name),
    get: (_, name) => {
      if (!has(name)) return undefined;
      const f = (...args) => send("call", name, args).value;
      f.valueOf = () => get(name);
      f.toString = () => String(get(name));
      f[Symbol.toPrimitive] = (hint) => (hint === "string" ? String(get(name)) : get(name));
      return f;
    },
    set: (_, name, value) => { send("set", String(name), [value]); return true; },
  });
  Object.defineProperty(window, "external", { value: external, configurable: true });
})();"#
        .replace("MARKER", marker)
}

/// Chromium des Systems; `NOCTA_PE_CHROMIUM` nennt ein anderes (Tests)
fn program() -> Option<PathBuf> {
    let own = std::env::var_os("NOCTA_PE_CHROMIUM").map(PathBuf::from);
    own.into_iter()
        .chain(["/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/bin/google-chrome"].map(PathBuf::from))
        .find(|p| p.exists())
}

/// Eigenes, leeres Profil je Programm, das mit ihm verschwindet: Eine Anmeldung bleibt nicht im Browser liegen, das Programm
/// verwahrt sein Zugangszeichen selbst. Reste nach einem Stromausfall räumt der nächste Start weg.
fn profile() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir);
    const PREFIX: &str = "nocta-webbrowser-";
    for e in std::fs::read_dir(&base)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let pid = name.strip_prefix(PREFIX).and_then(|r| r.split('-').next()).and_then(|p| p.parse::<u32>().ok());
        if pid.is_some_and(|p| !Path::new(&format!("/proc/{p}")).exists()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let dir = base.join(format!("{PREFIX}{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    Ok(dir)
}

type Answer = Result<Value, String>;
struct Extra {
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// Kopfzeilen, die Chromium selbst schicken will; [`Browser::decide`] ersetzt sonst alle
    usual: Value,
}
pub struct Browser {
    tx: Mutex<Option<std::io::PipeWriter>>,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, mpsc::Sender<Answer>>>,
    session: Mutex<String>,
    target: Mutex<String>,
    marker: String,
    /// Nummern der laufenden Fragen nach dem Titel: beim Aufbau der Seite, nach dem Laden
    title: [AtomicU64; 2],
    /// Kopfzeilen und Formulardaten für die nächste Seite (Navigate2)
    extra: Mutex<Option<Extra>>,
    sink: Box<dyn Fn(Event) + Send + Sync>,
}

impl Browser {
    /// Startet Chromium mit einer leeren Seite dieser Größe
    pub fn open(size: (i32, i32), sink: Box<dyn Fn(Event) + Send + Sync>) -> Result<Arc<Browser>, String> {
        let text = |e: std::io::Error| e.to_string();
        let program = program().ok_or("Chromium ist nicht installiert")?;
        let (commands, tx) = std::io::pipe().map_err(text)?;
        let (rx, answers) = std::io::pipe().map_err(text)?;
        let dir = profile().map_err(text)?;
        // Die Shell wartet auf Chromium und löscht das Profil, auch wenn das Windows-Programm vorher endet oder abstürzt
        let mut c = crate::win::host_command("/bin/sh");
        c.args(["-c", r#"dir=$1; shift; "$@"; rm -rf -- "$dir""#, "nocta-webbrowser"]).args([dir.as_os_str(), program.as_os_str()]);
        c.args(["--headless=new", "--remote-debugging-pipe", "--no-first-run", "--no-default-browser-check", "--disable-extensions"])
            .args(["--disable-sync", "--disable-background-networking", "--disable-component-update", "--password-store=basic"])
            .arg(format!("--user-data-dir={}", dir.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // SAFETY: geteuid hat keine Bedingungen
        if unsafe { libc::geteuid() } == 0 {
            c.arg("--no-sandbox"); // Als root (nur in Testumgebungen) verweigert Chromium sonst den Start
        }
        let (input, output) = (commands.as_raw_fd(), answers.as_raw_fd());
        // SAFETY: nur fcntl und dup2 zwischen fork und exec; die Umwege über hohe Nummern verhindern, dass sich 3 und 4 überschreiben
        unsafe {
            c.pre_exec(move || {
                let (a, b) = (libc::fcntl(input, libc::F_DUPFD, 10), libc::fcntl(output, libc::F_DUPFD, 10));
                if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::close(a);
                libc::close(b);
                Ok(())
            });
        }
        let mut child = c.arg("about:blank").spawn().map_err(text)?;
        drop((commands, answers));
        // Startet Chromium nicht, steht der Grund nur hier; alles andere wird gelesen und verworfen
        let (failure, reason) = mpsc::channel();
        let errors = child.stderr.take().expect("mit piped() gestartet");
        std::thread::spawn(move || {
            let mut last = String::new();
            for line in BufReader::new(errors).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).trim().to_string();
                if line.contains("FATAL") || (!line.is_empty() && !last.contains("FATAL")) {
                    last = line;
                }
            }
            let _ = failure.send(last);
        });
        let me = Arc::new(Browser {
            tx: Mutex::new(Some(tx)),
            next: AtomicU64::new(1),
            waiting: Mutex::default(),
            session: Mutex::default(),
            target: Mutex::default(),
            marker: marker(),
            title: Default::default(),
            extra: Mutex::default(),
            sink,
        });
        let reader = Arc::downgrade(&me);
        std::thread::spawn(move || {
            let mut rx = BufReader::new(rx);
            let mut line = Vec::new();
            while matches!(rx.read_until(0, &mut line), Ok(n) if n > 0) {
                line.pop();
                let Some(b) = reader.upgrade() else { break };
                if let Ok(v) = serde_json::from_slice::<Value>(&line) {
                    b.receive(v);
                }
                line.clear();
            }
            if let Some(b) = reader.upgrade() {
                b.waiting.lock().unwrap().clear();
                (b.sink)(Event::Gone);
            }
            drop(rx);
            let _ = child.wait();
        });
        match me.prepare(size) {
            Ok(()) => Ok(me),
            Err(e) => Err(format!("{e} ({}: {})", program.display(), reason.recv_timeout(Duration::from_secs(1)).unwrap_or_default())),
        }
    }

    fn prepare(&self, size: (i32, i32)) -> Result<(), String> {
        let version = self.browser("Browser.getVersion", json!({}))?;
        let pages = self.browser("Target.getTargets", json!({}))?;
        let page = pages["targetInfos"].as_array().and_then(|t| t.iter().find(|t| t["type"] == "page"));
        let id = page.and_then(|p| p["targetId"].as_str()).ok_or("Chromium hat keine Seite geöffnet")?.to_string();
        let s = self.browser("Target.attachToTarget", json!({ "targetId": id, "flatten": true }))?;
        *self.session.lock().unwrap() = s["sessionId"].as_str().unwrap_or_default().to_string();
        *self.target.lock().unwrap() = id;
        self.browser("Target.setDiscoverTargets", json!({ "discover": true }))?;
        self.browser("Browser.setDownloadBehavior", json!({ "behavior": "deny" }))?;
        self.page("Page.enable", json!({}))?;
        self.page("Runtime.enable", json!({}))?;
        // Manche Anmeldeseiten sperren alles, was sich „Headless“ nennt; es ist dasselbe Chromium
        let agent = version["userAgent"].as_str().unwrap_or_default().replace("HeadlessChrome", "Chrome");
        self.page("Emulation.setUserAgentOverride", json!({ "userAgent": agent }))?;
        self.page("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }))?;
        self.page("Page.addScriptToEvaluateOnNewDocument", json!({ "source": external_script(&self.marker) }))?;
        // Jede Seite zweimal anhalten: vor der Anfrage und bei einer Weiterleitung, denn deren Ziel kann eine Adresse sein, die
        // nur das Windows-Programm versteht
        let patterns =
            json!([{ "resourceType": "Document", "requestStage": "Request" }, { "resourceType": "Document", "requestStage": "Response" }]);
        self.page("Fetch.enable", json!({ "patterns": patterns }))?;
        self.resize(size);
        self.page("Page.startScreencast", json!({ "format": "png" }))?;
        Ok(())
    }

    fn post(&self, method: &str, params: Value, session: bool, answer: Option<mpsc::Sender<Answer>>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let mut m = json!({ "id": id, "method": method, "params": params });
        if session {
            m["sessionId"] = json!(*self.session.lock().unwrap());
        }
        if let Some(a) = answer {
            self.waiting.lock().unwrap().insert(id, a);
        }
        let mut bytes = m.to_string().into_bytes();
        bytes.push(0);
        let sent = self.tx.lock().unwrap().as_mut().is_some_and(|t| t.write_all(&bytes).is_ok());
        if !sent {
            self.waiting.lock().unwrap().remove(&id);
        }
        id
    }
    /// Chromium meldet Titeländerungen nicht von selbst: nachfragen, die Antwort kommt in [`Browser::receive`]
    fn ask_title(&self, loaded: bool) {
        let id = self.post("Runtime.evaluate", json!({ "expression": "document.title", "returnByValue": true }), true, None);
        self.title[loaded as usize].store(id, Ordering::SeqCst);
    }
    fn ask(&self, method: &str, params: Value, session: bool) -> Answer {
        let (tx, rx) = mpsc::channel();
        self.post(method, params, session, Some(tx));
        rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| Err(format!("Chromium antwortet nicht auf {method}")))
    }
    fn browser(&self, method: &str, params: Value) -> Answer {
        self.ask(method, params, false)
    }
    /// Befehl an die Seite, wartet auf die Antwort. Nie aus dem Lesefaden rufen.
    fn page(&self, method: &str, params: Value) -> Answer {
        self.ask(method, params, true)
    }
    /// Befehl an die Seite, ohne auf die Antwort zu warten
    fn tell(&self, method: &str, params: Value) {
        self.post(method, params, true, None);
    }

    fn receive(&self, v: Value) {
        if let Some(id) = v["id"].as_u64() {
            if let Some(i) = self.title.iter().position(|t| t.load(Ordering::SeqCst) == id) {
                if let Some(t) = v["result"]["result"]["value"].as_str() {
                    (self.sink)(Event::Title(t.to_string()));
                }
                // Erst jetzt „fertig“ melden: Programme lesen den Titel gleich danach
                if i == 1 {
                    (self.sink)(Event::Loaded);
                }
                return;
            }
            let waiting = self.waiting.lock().unwrap().remove(&id);
            if let Some(w) = waiting {
                let r = match v.get("error") {
                    Some(e) => Err(e["message"].as_str().unwrap_or("Fehler").to_string()),
                    None => Ok(v["result"].clone()),
                };
                let _ = w.send(r);
            }
            return;
        }
        let p = &v["params"];
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let own = *self.target.lock().unwrap() == p["frameId"].as_str().unwrap_or_default();
        match v["method"].as_str().unwrap_or_default() {
            "Page.screencastFrame" => {
                self.tell("Page.screencastFrameAck", json!({ "sessionId": p["sessionId"] }));
                if let Some((w, h, px)) = p["data"].as_str().and_then(picture) {
                    (self.sink)(Event::Frame(w, h, px));
                }
            }
            "Fetch.requestPaused" => self.paused(p, own),
            "Page.frameNavigated" => {
                let f = &p["frame"];
                let url = text(&f["url"]) + f["urlFragment"].as_str().unwrap_or_default();
                match f["unreachableUrl"].as_str() {
                    None => (self.sink)(Event::Navigated { url, main: f["parentId"].is_null() }),
                    Some(u) => (self.sink)(Event::Failed { url: u.to_string(), code: INET_E_RESOURCE_NOT_FOUND }),
                }
            }
            "Page.navigatedWithinDocument" => (self.sink)(Event::Navigated { url: text(&p["url"]), main: own }),
            "Page.domContentEventFired" => self.ask_title(false),
            "Page.loadEventFired" => self.ask_title(true),
            "Page.javascriptDialogOpening" => {
                let message = text(&p["message"]);
                match message.strip_prefix(self.marker.as_str()).and_then(|m| serde_json::from_str(m).ok()) {
                    Some(call) => (self.sink)(Event::External(call)),
                    None => (self.sink)(Event::Dialog { kind: text(&p["type"]), text: message }),
                }
            }
            "Target.targetCreated" if p["targetInfo"]["openerId"] == json!(*self.target.lock().unwrap()) => {
                self.post("Target.closeTarget", json!({ "targetId": p["targetInfo"]["targetId"] }), false, None);
                (self.sink)(Event::Popup(text(&p["targetInfo"]["url"])));
            }
            "Target.targetDestroyed" if p["targetId"] == json!(*self.target.lock().unwrap()) => (self.sink)(Event::CloseRequest),
            _ => {}
        }
    }
    /// Angehaltene Anfrage: Seiten vor dem Laden melden, Antworten durchwinken, außer sie leiten auf eine fremde Adresse um
    fn paused(&self, p: &Value, main: bool) {
        let id = p["requestId"].as_str().unwrap_or_default().to_string();
        let Some(status) = p["responseStatusCode"].as_u64() else {
            if !p["responseErrorReason"].is_null() {
                return self.tell("Fetch.continueRequest", json!({ "requestId": id }));
            }
            let url =
                format!("{}{}", p["request"]["url"].as_str().unwrap_or_default(), p["request"]["urlFragment"].as_str().unwrap_or_default());
            if let (true, Some(e)) = (main, self.extra.lock().unwrap().as_mut()) {
                e.usual = p["request"]["headers"].clone();
            }
            return (self.sink)(Event::Navigating { request: id, url, main });
        };
        let header = |h: &Value| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("location"));
        let to = p["responseHeaders"].as_array().and_then(|h| h.iter().find(|h| header(h))).and_then(|h| h["value"].as_str());
        if let (300..=399, Some(to)) = (status, to) {
            if foreign(to) {
                self.tell("Fetch.failRequest", json!({ "requestId": id, "errorReason": "Aborted" }));
                return (self.sink)(Event::Navigating { request: String::new(), url: to.to_string(), main });
            }
        }
        self.tell("Fetch.continueRequest", json!({ "requestId": id }));
    }

    // ---- Befehle -------------------------------------------------------------------------------------------

    pub fn navigate(&self, url: &str, headers: Vec<(String, String)>, body: Vec<u8>) {
        *self.extra.lock().unwrap() = (!headers.is_empty() || !body.is_empty()).then_some(Extra { headers, body, usual: Value::Null });
        self.tell("Page.navigate", json!({ "url": url }));
    }
    /// Antwort auf [`Event::Navigating`]
    pub fn decide(&self, request: &str, main: bool, go: bool) {
        if request.is_empty() {
            return; // Weiterleitung, die schon gestoppt ist
        }
        if !go {
            return self.tell("Fetch.failRequest", json!({ "requestId": request, "errorReason": "Aborted" }));
        }
        let mut c = json!({ "requestId": request });
        if let Some(e) = main.then(|| self.extra.lock().unwrap().take()).flatten() {
            if !e.body.is_empty() {
                c["method"] = json!("POST");
                c["postData"] = json!(crate::win::crypt32::b64_encode(&e.body));
            }
            let usual = e.usual.as_object().into_iter().flatten().map(|(n, v)| (n.clone(), v.as_str().unwrap_or_default().to_string()));
            let new = |n: &String| e.headers.iter().any(|(m, _)| m.eq_ignore_ascii_case(n));
            let all = usual.filter(|(n, _)| !new(n)).chain(e.headers.iter().cloned());
            c["headers"] = all.map(|(n, v)| json!({ "name": n, "value": v })).collect();
        }
        self.tell("Fetch.continueRequest", c);
    }
    /// Antwort auf [`Event::External`] und [`Event::Dialog`]
    pub fn answer(&self, accept: bool, text: &str) {
        self.tell("Page.handleJavaScriptDialog", json!({ "accept": accept, "promptText": text }));
    }
    pub fn resize(&self, (w, h): (i32, i32)) {
        let m = json!({ "width": w.max(1), "height": h.max(1), "deviceScaleFactor": 1, "mobile": false });
        self.tell("Emulation.setDeviceMetricsOverride", m);
    }
    pub fn reload(&self) {
        self.tell("Page.reload", json!({}));
    }
    pub fn stop(&self) {
        self.tell("Page.stopLoading", json!({}));
    }
    pub fn script(&self, source: &str) {
        self.tell("Runtime.evaluate", json!({ "expression": source, "userGesture": true }));
    }
    /// Text einfügen, als käme er aus der Zwischenablage
    pub fn insert(&self, text: &str) {
        self.tell("Input.insertText", json!({ "text": text }));
    }
    /// Der markierte Text. Nie aus dem Lesefaden rufen.
    pub fn selection(&self) -> Option<String> {
        const SCRIPT: &str =
            "(() => { const e = document.activeElement; return e && e.type !== 'password' && typeof e.selectionStart === 'number' \
                              ? e.value.slice(e.selectionStart, e.selectionEnd) : String(getSelection()); })()";
        let (tx, rx) = mpsc::channel();
        self.post("Runtime.evaluate", json!({ "expression": SCRIPT, "returnByValue": true }), true, Some(tx));
        let v = rx.recv_timeout(Duration::from_secs(1)).ok()?.ok()?;
        v["result"]["value"].as_str().map(str::to_string)
    }
    /// `Input.dispatchMouseEvent`
    pub fn mouse(&self, event: Value) {
        self.tell("Input.dispatchMouseEvent", event);
    }
    /// `Input.dispatchKeyEvent`
    pub fn key(&self, event: Value) {
        self.tell("Input.dispatchKeyEvent", event);
    }
    /// Leitung schließen; Chromium beendet sich daraufhin
    pub fn close(&self) {
        self.post("Browser.close", json!({}), false, None);
        self.tx.lock().unwrap().take();
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.close();
    }
}

pub const INET_E_RESOURCE_NOT_FOUND: i32 = 0x800C_0005_u32 as i32;

/// Adresse mit einem Schema, das Chromium nicht selbst lädt (`urn:…`, `ms-app://…`)
fn foreign(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else { return false };
    let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid && !["http", "https", "about", "data", "blob", "javascript", "file"].contains(&scheme.to_ascii_lowercase().as_str())
}

/// PNG aus dem Protokoll als 0xFFRRGGBB
fn picture(base64: &str) -> Option<(i32, i32, Vec<u32>)> {
    let bytes = crate::win::crypt32::b64_decode(base64)?;
    let mut d = png::Decoder::new(&bytes[..]);
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let i = r.next_frame(&mut buf).ok()?;
    let n = i.color_type.samples();
    let pixel = |p: &[u8]| if n >= 3 { u32::from_be_bytes([255, p[0], p[1], p[2]]) } else { u32::from_be_bytes([255, p[0], p[0], p[0]]) };
    Some((i.width as i32, i.height as i32, buf[..i.buffer_size()].chunks_exact(n).map(pixel).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Kleiner Server: `/` ruft `window.external`, `/weiter` leitet auf eine Adresse um, die nur das Programm versteht
    fn server() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    let mut first = String::new();
                    let _ = r.read_line(&mut first);
                    let mut length = 0;
                    loop {
                        let mut h = String::new();
                        if r.read_line(&mut h).unwrap_or(0) < 3 {
                            break;
                        }
                        if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = n.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0; length];
                    let _ = r.read_exact(&mut body);
                    let page = "<title>Nocta</title><body style='margin:0;background:#0000ff'><script>\
                                document.title = external.Add(2, 'drei') + ' ' + ('Fehlt' in external)</script>";
                    let answer = match first.split(' ').nth(1).unwrap_or_default() {
                        "/weiter" => "HTTP/1.1 302 Found\r\nLocation: urn:nocta:fertig?code=7\r\nContent-Length: 0\r\n\r\n".to_string(),
                        "/form" => {
                            let t = format!("<title>{} {}</title>", first.split(' ').next().unwrap(), String::from_utf8_lossy(&body));
                            format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{t}", t.len())
                        }
                        _ => format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{page}", page.len()),
                    };
                    let _ = (&s).write_all(answer.as_bytes());
                });
            }
        });
        port
    }

    #[test]
    fn a_page_loads_calls_back_and_shows_a_picture() {
        if program().is_none() {
            eprintln!("übersprungen: Chromium ist nicht installiert (NOCTA_PE_CHROMIUM)");
            return;
        }
        let (tx, rx) = mpsc::channel();
        let b = Browser::open((200, 100), Box::new(move |e| drop(tx.send(e)))).unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(20)).expect("Chromium meldet sich nicht mehr");
        let base = format!("http://127.0.0.1:{}", server());
        b.navigate(&base, vec![], vec![]);
        let (mut blue, mut title) = (false, String::new());
        while !blue || title != "2drei false" {
            match next() {
                Event::Navigating { request, main, url } => {
                    assert!(url.starts_with(&base) && main);
                    b.decide(&request, main, true);
                }
                Event::External(c) => match c["what"].as_str().unwrap() {
                    "has" => b.answer(true, &json!({ "value": c["name"] == "Add" }).to_string()),
                    "call" => {
                        assert_eq!(c["args"], json!([2, "drei"]));
                        b.answer(true, r#"{"value":"2drei"}"#);
                    }
                    other => panic!("{other}"),
                },
                Event::Frame(w, h, px) => blue = (w, h) == (200, 100) && px.iter().all(|p| *p == 0xFF00_00FF),
                Event::Title(t) => title = t,
                _ => {}
            }
        }
        // Formulardaten kommen als POST an
        b.navigate(&format!("{base}/form"), vec![("Content-Type".into(), "text/plain".into())], b"hallo".to_vec());
        while title != "POST hallo" {
            match next() {
                Event::Navigating { request, main, .. } => b.decide(&request, main, true),
                Event::Title(t) => title = t,
                _ => {}
            }
        }
        // Weiterleitung auf eine fremde Adresse: nur melden
        b.navigate(&format!("{base}/weiter"), vec![], vec![]);
        loop {
            match next() {
                Event::Navigating { request, main, url } if !request.is_empty() => {
                    assert!(url.ends_with("/weiter"));
                    b.decide(&request, main, true);
                }
                Event::Navigating { url, main, .. } => {
                    assert_eq!((url.as_str(), main), ("urn:nocta:fertig?code=7", true));
                    break;
                }
                _ => {}
            }
        }
        b.close();
        while !matches!(next(), Event::Gone) {}
    }
}
