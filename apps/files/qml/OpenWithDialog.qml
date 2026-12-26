// „Öffnen mit“ (D-166): Glaskarte im Fenster mit Suche, passenden Programmen zuerst, allen anderen
// darunter und „Immer damit öffnen“. Pfeile wählen, Enter öffnet, Escape schließt.
import QtQuick
import Nocta.Design

Item {
    id: dlg
    property var paths: []
    property var info: ({ apps: [], always: false, type: "" })
    property string chosen: ""
    signal failed(string text)
    signal closed()
    anchors.fill: parent
    visible: false
    // Auch wenn gerade der Schalter den Fokus hat
    Keys.onEscapePressed: close()
    Keys.onReturnPressed: accept()
    Keys.onEnterPressed: accept()

    readonly property var shown: {
        const q = find.text.trim().toLowerCase()
        return info.apps.filter(a => !q || a.name.toLowerCase().includes(q))
    }
    onShownChanged: if (!shown.some(a => a.id === chosen)) chosen = shown.length ? shown[0].id : ""

    function open(ps) {
        paths = ps; find.text = ""; always.checked = false
        info = openWith.choices(ps)
        chosen = info.apps.length ? info.apps[0].id : ""
        visible = true; show.restart(); find.forceActiveFocus()
        list.positionViewAtBeginning()
    }
    function close() { visible = false; closed() }
    function step(d) {
        const i = shown.findIndex(a => a.id === chosen)
        const n = Math.max(0, Math.min(shown.length - 1, i + d))
        if (shown.length) { chosen = shown[n].id; list.positionViewAtIndex(n, ListView.Contain) }
    }
    function accept() {
        if (!chosen) return
        const app = shown.find(a => a.id === chosen)
        close()
        if (!openWith.launch(chosen, paths)) { failed(qsTr("%1 konnte nicht gestartet werden").arg(app.name)); return }
        if (info.always && always.checked && !openWith.setDefault(chosen, paths)) failed(qsTr("Die Standard-App konnte nicht gespeichert werden"))
    }

    ParallelAnimation {
        id: show
        NumberAnimation { target: card; property: "scale"; from: 0.94; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        NumberAnimation { target: dlg; property: "opacity"; from: 0; to: 1; duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
    }
    Rectangle { anchors.fill: parent; color: Qt.rgba(0, 0, 0, 0.32) }
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onClicked: dlg.close(); onWheel: (w) => w.accepted = true }

    Rectangle {
        id: card
        anchors.centerIn: parent
        width: Math.min(420, parent.width - 32); height: Math.min(480, parent.height - 32)
        radius: Theme.radiusLg
        color: "#F21E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }

        Column {
            id: head
            x: 16; y: 14; width: parent.width - 32; spacing: 10
            Text {
                width: parent.width; elide: Text.ElideMiddle
                text: dlg.paths.length === 1 ? qsTr("„%1“ öffnen mit").arg(fs.nameOf(dlg.paths[0])) : qsTr("%1 Dateien öffnen mit").arg(dlg.paths.length)
                color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody + 2; font.weight: Font.DemiBold
            }
            NTextField {
                id: find
                width: parent.width
                placeholderText: qsTr("Programm suchen")
                Keys.onEscapePressed: dlg.close()
                Keys.onUpPressed: dlg.step(-1)
                Keys.onDownPressed: dlg.step(1)
                Keys.onReturnPressed: dlg.accept()
                Keys.onEnterPressed: dlg.accept()
            }
        }
        ListView {
            id: list
            anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: foot.top; margins: 10 }
            clip: true; boundsBehavior: Flickable.StopAtBounds
            model: dlg.shown
            delegate: Column {
                id: entry
                required property var modelData
                required property int index
                readonly property bool sel: dlg.chosen === modelData.id
                width: list.width
                Text {
                    visible: index === 0 || dlg.shown[index - 1] && dlg.shown[index - 1].recommended !== modelData.recommended
                    text: modelData.recommended ? qsTr("Passende Programme") : qsTr("Andere Programme")
                    leftPadding: 8; topPadding: index === 0 ? 2 : 10; bottomPadding: 4
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
                }
                Rectangle {
                    width: parent.width; height: 40; radius: Theme.radiusMd
                    color: entry.sel ? Theme.colorStateSelected : (rm.containsMouse ? Theme.colorStateHover : "transparent")
                    border.width: entry.sel ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Image {
                        id: pic
                        x: 8; anchors.verticalCenter: parent.verticalCenter; width: 26; height: 26
                        sourceSize: Qt.size(52, 52)
                        source: !entry.modelData.icon ? "" : entry.modelData.icon.startsWith("/") ? "file://" + entry.modelData.icon : "image://appicon/" + entry.modelData.icon
                    }
                    NGlyph { anchors.centerIn: pic; visible: pic.implicitWidth <= 1; width: 20; height: 20; name: "panel"; color: Theme.colorTextSecondary }
                    Text {
                        anchors { left: pic.right; leftMargin: 10; right: tag.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                        text: entry.modelData.name; elide: Text.ElideRight
                        color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                    }
                    Text {
                        id: tag
                        anchors { right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
                        text: entry.modelData.isDefault ? qsTr("Standard") : ""
                        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                    }
                    MouseArea {
                        id: rm; anchors.fill: parent; hoverEnabled: true
                        onClicked: dlg.chosen = entry.modelData.id
                        onDoubleClicked: { dlg.chosen = entry.modelData.id; dlg.accept() }
                        Accessible.role: Accessible.ListItem; Accessible.name: entry.modelData.name
                    }
                }
            }
            Text {
                anchors.centerIn: parent; visible: list.count === 0
                text: qsTr("Kein Programm gefunden"); color: Theme.colorTextTertiary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            }
        }
        Item {
            id: foot
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: 16 }
            height: always.visible ? 78 : 32
            NSwitch { id: always; visible: dlg.info.always; y: 6 }
            Column {
                visible: always.visible
                anchors { left: always.right; leftMargin: 10; right: parent.right }
                Text { text: qsTr("Immer damit öffnen"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                Text {
                    width: parent.width; elide: Text.ElideRight
                    text: dlg.info.type ? qsTr("Gilt für alle Dateien der Art „%1“").arg(dlg.info.type) : qsTr("Gilt für alle Dateien dieser Arten")
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                }
                TapHandler { onTapped: always.toggle() }
            }
            Row {
                anchors { right: parent.right; bottom: parent.bottom }
                spacing: 8
                Repeater {
                    model: [{ label: qsTr("Abbrechen"), main: false }, { label: qsTr("Öffnen"), main: true }]
                    delegate: Rectangle {
                        required property var modelData
                        width: bt.implicitWidth + 32; height: 32; radius: Theme.radiusMd
                        opacity: !modelData.main || dlg.chosen ? 1 : 0.4
                        color: modelData.main ? (bm.containsMouse ? Qt.lighter(Theme.colorAccent, 1.08) : Theme.colorAccent) : (bm.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06))
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Text { id: bt; anchors.centerIn: parent; text: modelData.label; color: modelData.main ? Theme.colorTextOnAccent : Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        MouseArea { id: bm; anchors.fill: parent; hoverEnabled: true; onClicked: modelData.main ? dlg.accept() : dlg.close()
                            Accessible.role: Accessible.Button; Accessible.name: modelData.label }
                    }
                }
            }
        }
    }
}
