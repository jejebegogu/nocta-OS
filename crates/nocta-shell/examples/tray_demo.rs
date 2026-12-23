//! Beispiel-App mit Statussymbol (StatusNotifierItem + DBusMenu) zum Prüfen der Leiste:
//! `cargo run -p nocta-shell --example tray_demo`. Klick und Menüeinträge werden auf stdout
//! gemeldet; „Beenden“ beendet das Beispiel.

use std::collections::HashMap;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, StructureBuilder, Value};

struct Item;

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    fn activate(&self, x: i32, y: i32) {
        println!("Activate {x},{y}");
    }
    fn context_menu(&self, x: i32, y: i32) {
        println!("ContextMenu {x},{y}");
    }
    #[zbus(property)]
    fn id(&self) -> String {
        "nocta-tray-demo".into()
    }
    #[zbus(property)]
    fn title(&self) -> String {
        "Nocta-Beispiel".into()
    }
    #[zbus(property)]
    fn status(&self) -> String {
        "Active".into()
    }
    /// Ring in Lagunentürkis (ARGB32, Netzwerk-Bytefolge)
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        let n = 22i32;
        let mut d = Vec::with_capacity((n * n * 4) as usize);
        for y in 0..n {
            for x in 0..n {
                let r = (((x as f32 - 10.5).powi(2) + (y as f32 - 10.5).powi(2)).sqrt() - 7.5).abs();
                let a = ((2.2 - r).clamp(0.0, 1.0) * 255.0) as u8;
                d.extend_from_slice(&[a, 0x5E, 0xE8, 0xD2]);
            }
        }
        vec![(n, n, d)]
    }
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/Menu").unwrap()
    }
}

struct Menu;

fn node(id: i32, props: &[(&str, Value<'static>)]) -> OwnedValue {
    let p: HashMap<String, OwnedValue> =
        props.iter().map(|(k, v)| (k.to_string(), OwnedValue::try_from(v.try_clone().unwrap()).unwrap())).collect();
    let s = StructureBuilder::new().add_field(id).add_field(p).add_field(Vec::<OwnedValue>::new()).build().unwrap();
    OwnedValue::try_from(Value::new(Value::from(s))).unwrap()
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }
    fn get_layout(&self, _parent: i32, _depth: i32, _props: Vec<String>) -> (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>)) {
        let kids = vec![
            node(1, &[("label", Value::from("_Hallo sagen"))]),
            node(2, &[("label", Value::from("Ausgegraut")), ("enabled", Value::from(false))]),
            node(3, &[("type", Value::from("separator"))]),
            node(4, &[("label", Value::from("Beenden"))]),
        ];
        (1, (0, HashMap::new(), kids))
    }
    fn event(&self, id: i32, kind: &str, _data: Value<'_>, _ts: u32) {
        println!("Menü {kind} {id}");
        if id == 4 && kind == "clicked" {
            std::process::exit(0);
        }
    }
}

fn main() -> zbus::Result<()> {
    let c = zbus::blocking::Connection::session()?;
    c.object_server().at("/StatusNotifierItem", Item)?;
    c.object_server().at("/Menu", Menu)?;
    let w = zbus::blocking::Proxy::new(&c, "org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher", "org.kde.StatusNotifierWatcher")?;
    w.call_method("RegisterStatusNotifierItem", &("/StatusNotifierItem",))?;
    println!("angemeldet");
    loop {
        std::thread::park();
    }
}
