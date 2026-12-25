//! D-Bus-Seite: org.freedesktop.impl.portal.ScreenCast für xdg-desktop-portal.
//!
//! Ablauf einer App: CreateSession, SelectSources (Arten, Zeiger), Start. Bei Start öffnet sich
//! die Auswahl als eigener Prozess; danach läuft die Freigabe in einem eigenen Thread, bis die
//! App die Sitzung schließt oder die Quelle verschwindet.
//!
//! Chromium und Electron (Discord) öffnen zwei Sitzungen: eine für ihre Vorschau, dann die richtige.
//! Damit nicht zweimal gefragt wird, bekommt die App die Wahl als `restore_data` mit und legt sie
//! bei der zweiten Sitzung wieder vor. Das gilt nur, solange die App läuft.

use crate::cast::{self, Started};
use crate::wl::{Capture, Pick, SCREEN, WINDOW};
use nocta_i18n::tf;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use zbus::object_server::ObjectServer;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::Connection;

const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.nocta";
const PATH: &str = "/org/freedesktop/portal/desktop";

/// Antwortcodes des Portals
const OK: u32 = 0;
const CANCELLED: u32 = 1;
const FAILED: u32 = 2;

/// Zeiger im Bild (Portal: 1 = ohne, 2 = im Bild)
const CURSOR_HIDDEN: u32 = 1;
const CURSOR_EMBEDDED: u32 = 2;

/// Kennung und Fassung der mitgegebenen Wahl
const RESTORE: (&str, u32) = ("nocta", 1);
/// Wahl merken: 0 = nie, 1 = solange die App läuft, 2 = dauerhaft. Dauerhaft gibt es nicht, sonst
/// könnte eine App später ohne Nachfrage übertragen.
const WHILE_RUNNING: u32 = 1;

type Dict = HashMap<String, OwnedValue>;

struct Session {
    types: u32,
    cursor: bool,
    /// Die App will die Wahl für ihre nächste Sitzung mitbekommen
    remember: bool,
    /// Wahl aus einer früheren Sitzung dieser App
    restored: Option<Pick>,
    /// Beendet Auswahl und Freigabe
    stop: Arc<AtomicBool>,
}

type Sessions = Arc<Mutex<HashMap<OwnedObjectPath, Session>>>;

struct ScreenCast {
    sessions: Sessions,
}

struct SessionObject {
    path: OwnedObjectPath,
    sessions: Sessions,
}

struct Request {
    stop: Arc<AtomicBool>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Session")]
impl SessionObject {
    async fn close(&self, #[zbus(object_server)] server: &ObjectServer) {
        if let Some(s) = self.sessions.lock().unwrap().remove(&self.path) {
            s.stop.store(true, Ordering::Relaxed);
        }
        let _ = server.remove::<SessionObject, _>(&self.path).await;
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        1
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    /// Die App hat ihre Anfrage zurückgezogen: Auswahl schließen
    fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn number(d: &Dict, key: &str) -> Option<u32> {
    d.get(key).and_then(|v| u32::try_from(v).ok())
}

/// Gewünschte Arten auf das Machbare beschränken. Ohne Angabe gilt laut Portal: Bildschirm.
fn wanted_types(options: &Dict) -> Option<u32> {
    let t = number(options, "types").unwrap_or(SCREEN) & (SCREEN | WINDOW);
    (t != 0).then_some(t)
}

#[zbus::interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl ScreenCast {
    async fn create_session(
        &self,
        _handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        _app_id: String,
        _options: Dict,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> (u32, Dict) {
        let path = OwnedObjectPath::from(session_handle);
        let session = Session { types: SCREEN, cursor: false, remember: false, restored: None, stop: Default::default() };
        self.sessions.lock().unwrap().insert(path.clone(), session);
        let object = SessionObject { path: path.clone(), sessions: self.sessions.clone() };
        match server.at(&path, object).await {
            Ok(_) => (OK, Dict::new()),
            Err(e) => {
                eprintln!("nocta-portal: Sitzung nicht angelegt: {e}");
                (FAILED, Dict::new())
            }
        }
    }

    fn select_sources(&self, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, _app_id: String, options: Dict) -> (u32, Dict) {
        let mut all = self.sessions.lock().unwrap();
        let (Some(s), Some(types)) = (all.get_mut(&OwnedObjectPath::from(session_handle)), wanted_types(&options)) else {
            return (FAILED, Dict::new());
        };
        s.types = types;
        s.cursor = number(&options, "cursor_mode") == Some(CURSOR_EMBEDDED);
        s.remember = number(&options, "persist_mode").is_some_and(|m| m >= WHILE_RUNNING);
        s.restored = options.get("restore_data").and_then(restored).filter(|p| kind(p) & types != 0);
        (OK, Dict::new())
    }

    async fn start(
        &self,
        handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        app_id: String,
        _parent_window: String,
        _options: Dict,
        #[zbus(connection)] conn: &Connection,
    ) -> (u32, Dict) {
        let path = OwnedObjectPath::from(session_handle);
        let found = self.sessions.lock().unwrap().get(&path).map(|s| {
            let ask = Ask { types: s.types, cursor: s.cursor, app_id, restored: s.restored.clone(), stop: s.stop.clone() };
            (ask, s.remember)
        });
        let Some((ask, remember)) = found else { return (FAILED, Dict::new()) };
        let request = conn.object_server().at(&handle, Request { stop: ask.stop.clone() }).await;
        let (tx, rx) = async_channel::bounded(1);
        let (bus, sessions) = (conn.clone(), self.sessions.clone());
        std::thread::spawn(move || share(&ask, &path, &tx, &bus, &sessions));
        let answer = rx.recv().await.unwrap_or((FAILED, None));
        if request.is_ok() {
            let _ = conn.object_server().remove::<Request, _>(&handle).await;
        }
        match answer {
            (OK, Some((started, pick))) => (OK, answer_with(started, &pick, remember)),
            (code, _) => (code, Dict::new()),
        }
    }

    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        SCREEN | WINDOW
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        CURSOR_HIDDEN | CURSOR_EMBEDDED
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }
}

fn kind(p: &Pick) -> u32 {
    match p {
        Pick::Screen(_) => SCREEN,
        Pick::Window(_) => WINDOW,
    }
}

/// Antwort auf Start: `streams` als a(ua{sv}), auf Wunsch dazu die Wahl als `restore_data` (suv)
fn answer_with(s: Started, pick: &Pick, remember: bool) -> Dict {
    let own = |v: Value| OwnedValue::try_from(v).expect("Wert ohne Deskriptoren");
    let mut props: HashMap<&str, Value> = HashMap::new();
    props.insert("size", Value::from((s.size.0 as i32, s.size.1 as i32)));
    props.insert("source_type", Value::from(kind(pick)));
    let mut d = Dict::from([("streams".to_string(), own(Value::from(vec![(s.node, props)])))]);
    if remember {
        let text = serde_json::to_string(pick).expect("Wahl als JSON");
        d.insert("persist_mode".into(), OwnedValue::from(WHILE_RUNNING));
        d.insert("restore_data".into(), own(Value::from((RESTORE.0, RESTORE.1, Value::from(text)))));
    }
    d
}

/// Wahl aus `restore_data` lesen; None bei fremden oder unlesbaren Daten
fn restored(v: &OwnedValue) -> Option<Pick> {
    let Value::Structure(s) = &**v else { return None };
    let [Value::Str(who), Value::U32(version), Value::Value(data)] = s.fields() else { return None };
    if (who.as_str(), *version) != RESTORE {
        return None;
    }
    serde_json::from_str(<&str>::try_from(&**data).ok()?).ok()
}

type Answer = (u32, Option<(Started, Pick)>);

/// Was eine App teilen will
struct Ask {
    types: u32,
    cursor: bool,
    app_id: String,
    restored: Option<Pick>,
    stop: Arc<AtomicBool>,
}

/// Auswahl zeigen und teilen (eigener Thread je Freigabe)
fn share(ask: &Ask, session: &OwnedObjectPath, tx: &async_channel::Sender<Answer>, bus: &Connection, sessions: &Sessions) {
    let known = ask.restored.clone().filter(|p| Capture::connect().is_ok_and(|c| c.has(p)));
    let pick = match known.map_or_else(|| choose(ask.types, &ask.app_id, &ask.stop), |p| Ok(Some(p))) {
        Ok(Some(p)) => p,
        Ok(None) => {
            let _ = tx.send_blocking((CANCELLED, None));
            return;
        }
        Err(e) => {
            eprintln!("nocta-portal: Auswahl fehlgeschlagen: {e}");
            let _ = tx.send_blocking((FAILED, None));
            return;
        }
    };
    let result = cast::run(&pick, ask.cursor, &ask.stop, |s| {
        let _ = tx.send_blocking((OK, Some((s, pick.clone()))));
    });
    if let Err(e) = result {
        eprintln!("nocta-portal: Freigabe beendet: {e}");
    }
    // Falls es gar nicht erst zum Strom kam; sonst wartet niemand mehr
    let _ = tx.try_send((FAILED, None));
    // Der App sagen, dass die Freigabe vorbei ist (Fenster geschlossen), wenn sie es nicht selbst war
    if sessions.lock().unwrap().remove(session).is_some() {
        let bus = zbus::blocking::Connection::from(bus.clone());
        let _ = bus.emit_signal(None::<&str>, session, "org.freedesktop.impl.portal.Session", "Closed", &());
        let _ = bus.object_server().remove::<SessionObject, _>(session);
    }
}

/// `nocta-portal auswahl` starten und auf die Wahl warten. None = abgebrochen.
fn choose(types: u32, app_id: &str, stop: &AtomicBool) -> Result<Option<Pick>, Box<dyn std::error::Error>> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(std::env::current_exe()?)
        .args(["auswahl", &types.to_string(), app_id])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    while child.try_wait()?.is_none() {
        if stop.load(Ordering::Relaxed) {
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(tf!("Auswahlfenster beendet mit {}", "Selection window ended with {}", out.status).into());
    }
    let text = String::from_utf8(out.stdout)?;
    Ok(if text.trim().is_empty() { None } else { Some(serde_json::from_str(text.trim())?) })
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let bus = zbus::blocking::connection::Builder::session()?
        .serve_at(PATH, ScreenCast { sessions: Sessions::default() })?
        .serve_at(PATH, crate::files::FileChooser)?
        .name(BUS_NAME)?
        .build()?;
    // Bis der Sitzungsbus weg ist (Abmelden)
    zbus::blocking::MessageIterator::from(&bus).for_each(drop);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(types: u32) -> Dict {
        Dict::from([("types".to_string(), OwnedValue::from(types))])
    }

    #[test]
    fn source_types_are_limited_to_what_works() {
        assert_eq!(wanted_types(&Dict::new()), Some(SCREEN));
        assert_eq!(wanted_types(&options(3)), Some(SCREEN | WINDOW));
        assert_eq!(wanted_types(&options(2 | 4)), Some(WINDOW));
        assert_eq!(wanted_types(&options(4)), None, "virtuelle Bildschirme gibt es nicht");
    }

    #[test]
    fn answer_has_the_signature_the_portal_expects() {
        let pick = Pick::Window("abc".into());
        let d = answer_with(Started { node: 42, size: (1920, 1080) }, &pick, true);
        assert_eq!(d["streams"].value_signature().to_string(), "a(ua{sv})");
        assert_eq!(d["restore_data"].value_signature().to_string(), "(suv)");
        assert_eq!(restored(&d["restore_data"]), Some(pick.clone()), "Wahl kommt unverändert zurück");
        assert!(!answer_with(Started { node: 1, size: (1, 1) }, &pick, false).contains_key("restore_data"));
    }

    #[test]
    fn foreign_restore_data_is_ignored() {
        let v = |who: &str, data: &str| OwnedValue::try_from(Value::from((who, 1u32, Value::from(data)))).unwrap();
        assert_eq!(restored(&v("wlroots", r#"{"screen":"DP-1"}"#)), None);
        assert_eq!(restored(&v("nocta", "kaputt")), None);
        assert_eq!(restored(&OwnedValue::from(7u32)), None);
    }
}
