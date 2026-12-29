// Neuer Ordner im Speichern-Fenster und beim Ordnerwählen: erst der Name, dann anlegen. Eingabe legt an,
// Escape schließt; ein Fehler steht in der Karte, und die Eingabe bleibt stehen.
import QtQuick
import Nocta.Design

Rectangle {
    id: c
    property string dir: ""
    property string error: ""
    signal made(string path)
    signal closed()
    anchors.fill: parent; visible: false
    color: Qt.rgba(0, 0, 0, 0.45)
    function open(where) {
        dir = where; error = ""; visible = true
        name.text = fs.freeFolderName(where); name.forceActiveFocus(); name.selectAll()
    }
    function close() { if (visible) { visible = false; closed() } }
    function create() {
        const n = name.text.trim()
        if (!n) return
        const p = fs.makeFolder(dir, n)
        if (p) { visible = false; made(p); return }
        error = fs.exists(dir, n) ? qsTr("Den Namen gibt es hier schon.") : qsTr("Ordner konnte nicht angelegt werden")
        name.forceActiveFocus(); name.selectAll()
    }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; hoverEnabled: true; onWheel: (w) => w.accepted = true; onClicked: c.close() }
    component Button: Rectangle {
        id: b
        property string label
        property bool strong: false
        signal clicked()
        width: t.implicitWidth + 32; height: 34; radius: 17
        color: strong ? (m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent) : m.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06)
        border.width: strong ? 0 : 1; border.color: Theme.colorBorder
        Text { id: t; anchors.centerIn: parent; text: b.label; color: b.strong ? Theme.colorTextOnAccent : Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
        MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; onClicked: b.clicked() }
        Accessible.role: Accessible.Button; Accessible.name: label
    }
    Rectangle {
        anchors.centerIn: parent
        width: 400; height: col.implicitHeight + 2 * Theme.spacingLg; radius: Theme.radiusLg
        color: Theme.colorSurfaceRaised; border.width: 1; border.color: Theme.colorEdgeLight
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
        Column {
            id: col
            x: Theme.spacingLg; y: Theme.spacingLg; width: parent.width - 2 * x; spacing: Theme.spacingMd
            Text { width: parent.width; elide: Text.ElideMiddle; textFormat: Text.PlainText; text: qsTr("Neuer Ordner in „%1“").arg(fs.nameOf(c.dir)); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
            NTextField {
                id: name
                width: parent.width; Accessible.name: qsTr("Name")
                onTextEdited: c.error = ""
                Keys.onReturnPressed: c.create()
                Keys.onEnterPressed: c.create()
            }
            Text { visible: c.error !== ""; width: parent.width; wrapMode: Text.Wrap; text: c.error; color: Theme.colorWarning; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
            Row {
                anchors.right: parent.right; spacing: Theme.spacingMd
                Button { label: qsTr("Abbrechen"); onClicked: c.close() }
                Button { label: qsTr("Anlegen"); strong: true; opacity: name.text.trim() ? 1 : 0.45; onClicked: c.create() }
            }
        }
    }
}
