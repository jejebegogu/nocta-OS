// Zeiger einzeln auswählen: jede Rolle (Pfeil, Link, Text …) mit dem Bild, das gerade gilt. Antippen öffnet die
// Auswahl (CursorPicker.qml) mit allen Zeigern von Nocta, aus Zeigerpaketen und anderen Themes (nocta-ctl cursor-list).
import QtQuick
import QtQuick.Layouts
import Nocta.Design

Item {
    id: sec
    property var fx: null // Stand vom Compositor (pointer_fx), null außerhalb einer Sitzung
    property Item overlay
    property var roles: []
    property var packs: []
    property string error: ""
    property bool wantOpen: false // nach dem Einfügen die Auswahl mit dem neuen Paket zeigen
    readonly property bool changed: roles.some(r => !!r.source)
    // Farbe, Theme oder Rollen haben sich geändert, dann stimmen die Bilder nicht mehr
    readonly property string stamp: fx ? JSON.stringify([fx.theme, fx.color, fx.roles]) : ""
    readonly property var names: ({
        "default": qsTr("Pfeil"), "pointer": qsTr("Link"), "grab": qsTr("Offene Hand"), "grabbing": qsTr("Greifende Hand"),
        "text": qsTr("Text"), "wait": qsTr("Beschäftigt"), "progress": qsTr("Im Hintergrund"), "crosshair": qsTr("Fadenkreuz"),
        "move": qsTr("Verschieben"), "not-allowed": qsTr("Verboten"), "ew-resize": qsTr("Breite ändern"),
        "ns-resize": qsTr("Höhe ändern"), "nwse-resize": qsTr("Diagonal ↘"), "nesw-resize": qsTr("Diagonal ↙")
    })
    // Häufiges zuerst
    readonly property var order: ["default", "pointer", "text", "grab", "grabbing", "wait", "progress", "move", "ew-resize", "ns-resize", "nwse-resize", "nesw-resize", "not-allowed", "crosshair"]
    function refresh() { ctl.runAsync("cursor-list", ["cursor-list"]) }
    function assign(role, source) { error = ""; ctl.runAsync("cursor-role", ["cursor-role", role, source]) }
    // Die Bilder entstehen erst, wenn jemand hinschaut
    onStampChanged: if (visible) refresh()
    onVisibleChanged: if (visible) refresh()
    Component.onCompleted: if (visible) refresh()

    Layout.fillWidth: true
    implicitHeight: col.implicitHeight + 28

    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "cursor-list" && r.ok) {
                sec.roles = sec.order.map(n => r.roles.find(x => x.role === n)).filter(x => !!x)
                sec.packs = r.packs
                if (sec.wantOpen) { sec.wantOpen = false; if (!picker.visible) picker.open("pointer") }
            } else if (tag === "cursor-role") {
                if (!r.ok) sec.error = r.error || qsTr("Der Zeiger ließ sich nicht setzen.")
                sec.refresh()
            } else if (tag === "cursor-import") {
                files.busy = false
                if (r.ok) { files.close(); picker.pack = r.theme; sec.wantOpen = true; sec.refresh() }
                else files.error = r.error || qsTr("Das Zeigerpaket ließ sich nicht einlesen.")
            } else if (tag === "cursor-remove") {
                if (!r.ok) sec.error = r.error || qsTr("Das Zeigerpaket ließ sich nicht entfernen.")
                sec.refresh()
            }
        }
    }
    CursorPicker {
        id: picker
        parent: sec.overlay
        anchors.fill: parent
        roles: sec.roles; packs: sec.packs; names: sec.names; error: sec.error
        onAssigned: (role, source) => sec.assign(role, source)
        onImportWanted: files.open()
        onRemoveWanted: (name) => ctl.runAsync("cursor-remove", ["cursor-remove", name])
    }
    ImagePicker {
        id: files
        parent: sec.overlay
        anchors.fill: parent
        title: qsTr("Zeigerpaket auswählen")
        hint: qsTr("ZIP mit Windows-Zeigern oder eine einzelne CUR- oder ANI-Datei")
        emptyText: qsTr("Hier liegen keine Ordner oder Zeigerpakete")
        preview: false
        formats: ["zip", "cur", "ani"]
        start: (places.find(f => f.name === qsTr("Downloads")) || places[0] || { url: "file:///" }).url
        onChosen: (path) => { busy = true; error = ""; ctl.runAsync("cursor-import", ["cursor-import", path]) }
    }

    ColumnLayout {
        id: col
        anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top
        anchors.leftMargin: Theme.spacingLg; anchors.rightMargin: Theme.spacingLg; anchors.topMargin: 14
        spacing: 12
        RowLayout {
            spacing: 10
            ColumnLayout {
                spacing: 2
                Text {
                    text: qsTr("Einzelne Zeiger"); color: Theme.colorTextPrimary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
                }
                Text {
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: sec.fx ? qsTr("Zeiger antippen und ein anderes Bild dafür aussuchen, auch aus Windows-Zeigerpaketen.") : qsTr("Nur in einer Nocta-Sitzung verfügbar")
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                }
            }
            TextButton { visible: sec.changed; enabled: !!sec.fx; text: qsTr("Alle zurücksetzen"); onClicked: sec.assign("all", "") }
            TextButton { enabled: !!sec.fx; text: qsTr("Paket einfügen …"); onClicked: files.open() }
        }
        // Das Raster richtet sich nach dem Platz, nie umgekehrt: Stünde es selbst im Layout, nennte es ihm
        // seine Breite als Wunsch und rechnete aus der Antwort die nächste. Qt 6.8 kam da nicht heraus (D-236)
        Item {
            id: room
            Layout.fillWidth: true
            implicitHeight: grid.implicitHeight
            Grid {
                id: grid
                spacing: 8
                columns: Math.max(3, Math.floor((room.width + spacing) / 108))
                readonly property real cell: Math.floor((room.width - (columns - 1) * spacing) / columns)
                Repeater {
                    model: sec.roles
                    delegate: PointerTile {
                        required property var modelData
                        width: grid.cell
                        pictureSize: 36; implicitHeight: 74
                        enabled: !!sec.fx
                        label: sec.names[modelData.role]; preview: modelData.preview; marked: !!modelData.source
                        onPicked: { sec.error = ""; picker.open(modelData.role) }
                    }
                }
            }
        }
    }
    Rectangle {
        anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
        anchors.leftMargin: Theme.spacingLg
        height: 1; color: Theme.colorBorder
    }
}
