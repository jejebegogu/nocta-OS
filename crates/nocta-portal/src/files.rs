//! org.freedesktop.impl.portal.FileChooser (D-135): Öffnen-, Speichern- und Ordner-Dialoge anderer
//! Apps (Claude, Firefox, Flatpaks) im Nocta-Look. Gezeigt wird die Dateiauswahl von Dateien
//! (`nocta-files --pick JSON`, apps/files/pick.h); dieser Teil übersetzt nur zwischen Portal und
//! Dialog: Optionen → JSON, gewählte Pfade → file://-URIs.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::Connection;

type Dict = HashMap<String, OwnedValue>;

const OK: u32 = 0;
const CANCELLED: u32 = 1;
const FAILED: u32 = 2;

/// Ein Filter des Portals: Name und Liste aus (0 = Muster, 1 = Mime-Typ, Text)
pub type Filter = (String, Vec<(u32, String)>);

#[derive(Debug, Default, PartialEq)]
pub struct Ask {
    pub mode: &'static str,
    pub title: String,
    pub accept: String,
    pub multiple: bool,
    pub folder: String,
    pub name: String,
    pub filters: Vec<Filter>,
    pub filter: usize,
    /// SaveFiles: diese Dateinamen kommen in den gewählten Ordner
    pub files: Vec<String>,
}

fn text(d: &Dict, k: &str) -> String {
    d.get(k).and_then(|v| <&str>::try_from(&**v).ok()).unwrap_or_default().to_string()
}

fn flag(d: &Dict, k: &str) -> bool {
    d.get(k).and_then(|v| bool::try_from(&**v).ok()).unwrap_or(false)
}

/// Pfad als Bytefolge mit abschließender Null (Portal-Typ ay)
fn bytes_path(v: &OwnedValue) -> Option<String> {
    let b: Vec<u8> = v.try_clone().ok()?.try_into().ok()?;
    let b = b.strip_suffix(&[0]).unwrap_or(&b);
    (!b.is_empty()).then(|| String::from_utf8_lossy(b).into_owned())
}

fn filters(d: &Dict) -> Vec<Filter> {
    d.get("filters").and_then(|v| v.try_clone().ok()).and_then(|v| Vec::<Filter>::try_from(v).ok()).unwrap_or_default()
}

/// Portal-Optionen in eine Anfrage an den Dialog übersetzen
pub fn ask_from(mode: &'static str, title: &str, o: &Dict) -> Ask {
    let directory = flag(o, "directory");
    let mode = if mode == "open" && directory { "folder" } else { mode };
    let fs = filters(o);
    let current: Option<Filter> = o.get("current_filter").and_then(|v| v.try_clone().ok()).and_then(|v| Filter::try_from(v).ok());
    let filter = current.and_then(|c| fs.iter().position(|f| *f == c)).unwrap_or(0);
    let current_file = o.get("current_file").and_then(bytes_path);
    let folder = o
        .get("current_folder")
        .and_then(bytes_path)
        .or_else(|| current_file.as_deref().and_then(|f| std::path::Path::new(f).parent()).map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let mut name = text(o, "current_name");
    if name.is_empty() {
        if let Some(f) = &current_file {
            name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        }
    }
    let files = o
        .get("files")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<Vec<u8>>::try_from(v).ok())
        .map(|l| l.into_iter().map(|b| String::from_utf8_lossy(b.strip_suffix(&[0]).unwrap_or(&b)).into_owned()).collect())
        .unwrap_or_default();
    Ask {
        mode,
        title: title.to_string(),
        accept: text(o, "accept_label"),
        multiple: flag(o, "multiple"),
        folder,
        name,
        filters: fs,
        filter,
        files,
    }
}

/// Anfrage als JSON für `nocta-files --pick`
pub fn request_json(a: &Ask) -> String {
    let filters: Vec<_> = a
        .filters
        .iter()
        .map(|(name, rules)| {
            let globs: Vec<_> = rules.iter().filter(|r| r.0 == 0).map(|r| &r.1).collect();
            let mimes: Vec<_> = rules.iter().filter(|r| r.0 == 1).map(|r| &r.1).collect();
            serde_json::json!({"name": name, "globs": globs, "mimes": mimes})
        })
        .collect();
    serde_json::json!({
        "mode": a.mode, "title": a.title, "accept": a.accept, "multiple": a.multiple,
        "folder": a.folder, "name": a.name, "filters": filters, "filter": a.filter,
    })
    .to_string()
}

/// Pfad als file://-URI (Prozentkodierung nach RFC 3986, „/“ bleibt)
pub fn uri(path: &str) -> String {
    let mut out = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Antwort des Dialogs ({"paths":[…],"filter":N}) in die Portal-Ergebnisse übersetzen
pub fn results(a: &Ask, out: &str) -> Option<Dict> {
    let v: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
    let paths: Vec<String> = v["paths"].as_array()?.iter().filter_map(|p| p.as_str().map(str::to_string)).collect();
    if paths.is_empty() {
        return None;
    }
    let uris: Vec<String> = if a.files.is_empty() {
        paths.iter().map(|p| uri(p)).collect()
    } else {
        // SaveFiles: gewählter Ordner + die vorgegebenen Namen
        a.files.iter().map(|f| uri(&format!("{}/{}", paths[0].trim_end_matches('/'), f))).collect()
    };
    let own = |v: Value| OwnedValue::try_from(v).expect("Wert ohne Deskriptoren");
    let mut d = Dict::from([("uris".to_string(), own(Value::from(uris)))]);
    if let Some(f) = v["filter"].as_u64().and_then(|i| a.filters.get(i as usize)) {
        d.insert("current_filter".into(), own(Value::from(f.clone())));
    }
    Some(d)
}

pub struct FileChooser;

struct Request {
    stop: Arc<AtomicBool>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl FileChooser {
    async fn ask(&self, handle: ObjectPath<'_>, a: Ask, conn: &Connection) -> (u32, Dict) {
        let stop = Arc::new(AtomicBool::new(false));
        let request = conn.object_server().at(&handle, Request { stop: stop.clone() }).await;
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let r = match show(&a, &stop) {
                Ok(Some(out)) => results(&a, &out).map_or((CANCELLED, Dict::new()), |d| (OK, d)),
                Ok(None) => (CANCELLED, Dict::new()),
                Err(e) => {
                    eprintln!("nocta-portal: Dateiauswahl fehlgeschlagen: {e}");
                    (FAILED, Dict::new())
                }
            };
            let _ = tx.send_blocking(r);
        });
        let answer = rx.recv().await.unwrap_or((FAILED, Dict::new()));
        if request.is_ok() {
            let _ = conn.object_server().remove::<Request, _>(&handle).await;
        }
        answer
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl FileChooser {
    async fn open_file(
        &self,
        handle: ObjectPath<'_>,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: Dict,
        #[zbus(connection)] conn: &Connection,
    ) -> (u32, Dict) {
        self.ask(handle, ask_from("open", &title, &options), conn).await
    }

    async fn save_file(
        &self,
        handle: ObjectPath<'_>,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: Dict,
        #[zbus(connection)] conn: &Connection,
    ) -> (u32, Dict) {
        self.ask(handle, ask_from("save", &title, &options), conn).await
    }

    async fn save_files(
        &self,
        handle: ObjectPath<'_>,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: Dict,
        #[zbus(connection)] conn: &Connection,
    ) -> (u32, Dict) {
        let mut a = ask_from("folder", &title, &options);
        a.mode = "folder";
        self.ask(handle, a, conn).await
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }
}

/// Dialog zeigen; Some(Ausgabe) nach Bestätigen, None nach Abbrechen oder Zurückziehen
fn show(a: &Ask, stop: &AtomicBool) -> Result<Option<String>, Box<dyn std::error::Error>> {
    use std::process::{Command, Stdio};
    let bin = std::env::var("NOCTA_FILES").unwrap_or_else(|_| "nocta-files".into());
    let mut child = Command::new(bin).args(["--pick", &request_json(a)]).stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    while child.try_wait()?.is_none() {
        if stop.load(Ordering::Relaxed) {
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let out = child.wait_with_output()?;
    Ok(out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(v: Value) -> OwnedValue {
        OwnedValue::try_from(v).unwrap()
    }

    #[test]
    fn options_become_a_dialog_request() {
        let images: Filter = ("Bilder".into(), vec![(1, "image/*".into()), (0, "*.webp".into())]);
        let all: Filter = ("Alle".into(), vec![(0, "*".into())]);
        let o = Dict::from([
            ("multiple".to_string(), own(Value::from(true))),
            ("accept_label".to_string(), own(Value::from("_Anhängen"))),
            ("filters".to_string(), own(Value::from(vec![images.clone(), all.clone()]))),
            ("current_filter".to_string(), own(Value::from(all.clone()))),
            ("current_folder".to_string(), own(Value::from(b"/home/a/Bilder\0".to_vec()))),
        ]);
        let a = ask_from("open", "Open Files", &o);
        assert_eq!((a.mode, a.multiple, a.filter, a.folder.as_str()), ("open", true, 1, "/home/a/Bilder"));
        let j: serde_json::Value = serde_json::from_str(&request_json(&a)).unwrap();
        assert_eq!(j["filters"][0]["mimes"][0], "image/*");
        assert_eq!(j["filters"][0]["globs"][0], "*.webp");
        assert_eq!(j["accept"], "_Anhängen");
        // Ordner wählen ist OpenFile mit directory
        let d = ask_from("open", "", &Dict::from([("directory".to_string(), own(Value::from(true)))]));
        assert_eq!(d.mode, "folder");
        // Speichern: Name und Ordner aus current_file
        let s = ask_from("save", "", &Dict::from([("current_file".to_string(), own(Value::from(b"/tmp/x/Bericht.pdf\0".to_vec())))]));
        assert_eq!((s.name.as_str(), s.folder.as_str()), ("Bericht.pdf", "/tmp/x"));
    }

    #[test]
    fn answer_has_uris_and_filter() {
        let a = Ask { filters: vec![("Alle".into(), vec![(0, "*".into())])], ..Default::default() };
        let d = results(&a, r#"{"paths":["/home/a/Mein Foto (1).png","/home/a/ä.txt"],"filter":0}"#).unwrap();
        assert_eq!(d["uris"].value_signature().to_string(), "as");
        let uris: Vec<String> = d["uris"].try_clone().unwrap().try_into().unwrap();
        assert_eq!(uris, ["file:///home/a/Mein%20Foto%20%281%29.png", "file:///home/a/%C3%A4.txt"]);
        assert_eq!(d["current_filter"].value_signature().to_string(), "(sa(us))");
        assert!(results(&a, r#"{"paths":[]}"#).is_none());
        // SaveFiles: Ordner + Namen
        let s = Ask { files: vec!["a.txt".into(), "b.txt".into()], ..Default::default() };
        let uris: Vec<String> =
            results(&s, r#"{"paths":["/tmp/z"],"filter":-1}"#).unwrap()["uris"].try_clone().unwrap().try_into().unwrap();
        assert_eq!(uris, ["file:///tmp/z/a.txt", "file:///tmp/z/b.txt"]);
    }
}
