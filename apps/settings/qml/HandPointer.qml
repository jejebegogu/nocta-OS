// Hand-Zeiger: aus welchem Theme die Hände kommen, und Einlesen eines Windows-Zeigerpakets
// (nocta-ctl cursor-import). Der Pfeil und alle anderen Formen bleiben, wie sie sind.
import QtQuick
import Nocta.Design

NRow {
    id: row
    property var fx: null // Stand vom Compositor (pointer_fx), null außerhalb einer Sitzung
    property Item overlay
    title: qsTr("Hand-Zeiger")
    subtitle: !fx ? qsTr("Nur in einer Nocta-Sitzung verfügbar") : qsTr("Nur die Hand auf Links und beim Greifen. Windows-Zeigerpakete lassen sich einfügen.")

    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag !== "cursor-import") return
            picker.busy = false
            if (r.ok && ctl.set("cursor_hands", r.theme)) picker.close()
            else picker.error = r.error || qsTr("Das Zeigerpaket ließ sich nicht einlesen.")
        }
    }
    ImagePicker {
        id: picker
        parent: row.overlay
        anchors.fill: parent
        title: qsTr("Zeigerpaket auswählen")
        hint: qsTr("ZIP mit Windows-Zeigern oder eine CUR-Datei aus dem Paket")
        emptyText: qsTr("Hier liegen keine Ordner oder Zeigerpakete")
        preview: false
        formats: ["zip", "cur"]
        start: (places.find(f => f.name === qsTr("Downloads")) || places[0] || { url: "file:///" }).url
        onChosen: (path) => { busy = true; error = ""; ctl.runAsync("cursor-import", ["cursor-import", path]) }
    }
    Row {
        spacing: 10
        NSelect {
            anchors.verticalCenter: parent.verticalCenter
            enabled: !!row.fx
            model: {
                const out = [{ value: "", label: qsTr("Wie der Zeiger") }]
                for (const t of (row.fx && row.fx.themes) || [])
                    if (t !== "nocta-zeiger") out.push({ value: t, label: t })
                return out
            }
            current: row.fx && row.fx.hands ? row.fx.hands : ""
            onPicked: (v) => ctl.set("cursor_hands", v)
        }
        TextButton { anchors.verticalCenter: parent.verticalCenter; enabled: !!row.fx; text: qsTr("Einfügen …"); onClicked: picker.open() }
    }
}
