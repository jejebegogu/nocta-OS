// Einstellungen → System: womit Bildschirmfotos anfangen (nocta-ctl screenshot, D-203)
import QtQuick
import QtQuick.Layouts
import Nocta.Design

NGroup {
    id: g
    property bool active: false
    property var prefs: ({ format: "png", seconds: 5, choices: [] })
    property string error: ""
    title: qsTr("Bildschirmfotos")
    onActiveChanged: if (active) load()
    Component.onCompleted: if (active) load()
    function load() {
        const r = ctl.run(["screenshot"])
        if (r.ok) prefs = r
    }
    function save(key, value) {
        const r = ctl.run(["screenshot", "set", key, String(value)])
        error = r.ok ? "" : r.error || qsTr("Nicht gespeichert")
        load()
    }
    NRow {
        title: qsTr("Format")
        subtitle: g.error || (g.prefs.format === "gif" || g.prefs.format === "webp"
            ? qsTr("Vorauswahl nach Super+Umschalt+S. Die Druck-Taste macht weiter ein PNG.")
            : qsTr("Vorauswahl nach Super+Umschalt+S, dort jederzeit umschaltbar. Gilt auch für die Druck-Taste."))
        NSelect {
            model: ["png", "jpeg", "gif", "webp"].map(f => ({ value: f, label: f === "webp" ? "WebP" : f.toUpperCase() }))
            current: g.prefs.format
            onPicked: v => g.save("format", v)
        }
    }
    NRow {
        title: qsTr("Dauer von Aufnahmen")
        subtitle: qsTr("Für GIF und WebP. Danach endet die Aufnahme von selbst. Früher geht es mit Stopp oder noch einmal Super+Umschalt+S.")
        divider: false
        NSelect {
            model: (g.prefs.choices || []).map(s => ({ value: String(s), label: qsTr("%1 Sekunden").arg(s) }))
            current: String(g.prefs.seconds)
            onPicked: v => g.save("seconds", v)
        }
    }
}
