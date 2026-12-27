// Einstellungen → System: wohin Bildschirmfotos und Fehlerberichte kommen (nocta-ctl folders, D-195)
import QtQuick
import QtQuick.Layouts
import Nocta.Design

NGroup {
    id: g
    property bool active: false
    property var folders: ({})   // Schlüssel → {path, custom, missing}
    property var errors: ({})
    property string picking: ""  // Schlüssel, für den die Dateiauswahl offen ist
    title: qsTr("Speicherorte")
    onActiveChanged: if (active) load()
    Component.onCompleted: if (active) load()
    function load() {
        const m = {}
        for (const f of ctl.run(["folders"]).folders || []) m[f.key] = f
        folders = m
    }
    function fail(key, text) { const e = Object.assign({}, errors); e[key] = text; errors = e }
    function save(key, args) {
        const r = ctl.run(["folders"].concat(args))
        fail(key, r.ok ? "" : r.error || qsTr("Nicht gespeichert"))
        load()
    }
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag !== "save-folder" || g.picking === "") return
            const key = g.picking
            g.picking = ""
            if (r.ok) g.save(key, ["set", key, r.path])
            else if (r.error) g.fail(key, r.error)
        }
    }
    Repeater {
        model: [{ key: "screenshots", title: qsTr("Bildschirmfotos") }, { key: "reports", title: qsTr("Fehlerberichte") }]
        delegate: NRow {
            id: row
            required property var modelData
            required property int index
            readonly property string key: modelData.key
            readonly property var f: g.folders[key] || ({ path: "", custom: false, missing: false })
            title: modelData.title; divider: index === 0
            subtitle: g.errors[key] || (f.missing ? qsTr("%1 ist gerade nicht erreichbar. Bis dahin gilt der übliche Ordner.").arg(f.path) : f.path)
            Row {
                spacing: Theme.spacingSm
                TextButton { visible: row.f.custom; text: qsTr("Zurücksetzen"); onClicked: g.save(row.key, ["reset", row.key]) }
                TextButton {
                    text: qsTr("Öffnen")
                    onClicked: {
                        // Legt den Ordner auch an, falls dort noch nie etwas gelandet ist
                        const r = ctl.run(["folders", "ensure", row.key])
                        if (!r.ok || !ctl.launchWith("nocta-files", [r.path])) g.fail(row.key, r.error || qsTr("Konnte nicht geöffnet werden"))
                    }
                }
                TextButton {
                    text: qsTr("Ändern"); enabled: g.picking === ""
                    onClicked: { g.picking = row.key; ctl.pickFolder("save-folder", row.modelData.title, ctl.run(["folders", "ensure", row.key]).path || row.f.path) }
                }
            }
        }
    }
}
