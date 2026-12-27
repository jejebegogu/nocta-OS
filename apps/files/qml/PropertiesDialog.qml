// „Eigenschaften“ (D-195): Glaskarte im Fenster mit vollem Namen, Größe, Datum und Ort. Alles lässt sich
// markieren und kopieren. Escape, Enter oder ein Klick daneben schließt.
import QtQuick
import Nocta.Design

Item {
    id: dlg
    property var info: ({ name: "", path: "", kind: "other", ext: "", rows: [], counting: false })
    property string size: ""
    property string content: ""
    property bool counted: false
    signal closed()
    anchors.fill: parent
    visible: false
    Keys.onEscapePressed: close()
    Keys.onReturnPressed: close()
    Keys.onEnterPressed: close()

    function open(paths) {
        size = ""; content = ""; counted = false; copied.stop()
        info = properties.describe(paths)
        body.contentY = 0
        visible = true; show.restart(); forceActiveFocus()
    }
    function close() { properties.stop(); visible = false; closed() }
    Connections {
        target: properties
        function onTotal(size, content, finished) { dlg.size = size; dlg.content = content; dlg.counted = finished }
    }

    ParallelAnimation {
        id: show
        NumberAnimation { target: card; property: "scale"; from: 0.94; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        NumberAnimation { target: dlg; property: "opacity"; from: 0; to: 1; duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
    }
    Rectangle { anchors.fill: parent; color: Qt.rgba(0, 0, 0, 0.32) }
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onClicked: dlg.close(); onWheel: (w) => w.accepted = true }

    component Words: TextEdit {
        readOnly: true; selectByMouse: true; wrapMode: TextEdit.Wrap; textFormat: TextEdit.PlainText
        color: Theme.colorTextPrimary; selectionColor: Theme.colorAccent; selectedTextColor: Theme.colorTextOnAccent
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        Keys.onEscapePressed: dlg.close()
    }
    component Line: Row {
        id: line
        property string label
        property string value
        width: parent ? parent.width : 0; spacing: 12
        Text {
            width: 104; horizontalAlignment: Text.AlignRight; wrapMode: Text.Wrap
            text: line.label; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        }
        Words { width: parent.width - 116; text: line.value; Accessible.name: line.label + ": " + line.value }
    }

    Rectangle {
        id: card
        anchors.centerIn: parent
        width: Math.min(460, parent.width - 32)
        height: Math.min(col.implicitHeight + 32 + foot.height + 12, parent.height - 32)
        radius: Theme.radiusLg
        color: "#F21E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
        Accessible.role: Accessible.Dialog; Accessible.name: qsTr("Eigenschaften")
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }

        Flickable {
            id: body
            anchors { left: parent.left; right: parent.right; top: parent.top; bottom: foot.top; margins: 16; bottomMargin: 12 }
            contentHeight: col.implicitHeight; clip: true
            interactive: contentHeight > height; boundsBehavior: Flickable.StopAtBounds
            Column {
                id: col
                width: body.width; spacing: 9
                Row {
                    width: parent.width; spacing: 14; bottomPadding: 6
                    FileIcon { id: pic; width: 52; height: 52; kind: dlg.info.kind; ext: dlg.info.ext }
                    Words {
                        width: parent.width - pic.width - 14; anchors.verticalCenter: parent.verticalCenter
                        text: dlg.info.name; wrapMode: TextEdit.WrapAtWordBoundaryOrAnywhere
                        font.pixelSize: Theme.fontSizeBody + 2; font.weight: Font.DemiBold
                    }
                }
                Line { visible: dlg.info.counting; label: qsTr("Größe"); value: (dlg.size || qsTr("Wird gezählt …")) + (dlg.size && !dlg.counted ? " …" : "") }
                Line { visible: dlg.info.counting && dlg.content !== ""; label: qsTr("Inhalt"); value: dlg.content }
                Repeater {
                    model: dlg.info.rows
                    delegate: Line { required property var modelData; label: modelData.label; value: modelData.value }
                }
            }
        }
        TextEdit { id: clip; visible: false; text: dlg.info.path }
        Timer { id: copied; interval: 1600 }
        Row {
            id: foot
            anchors { right: parent.right; bottom: parent.bottom; margins: 16 }
            height: 32; spacing: 8
            Repeater {
                model: [{ id: "copy", label: copied.running ? qsTr("Kopiert") : qsTr("Pfad kopieren") }, { id: "close", label: qsTr("Schließen") }]
                delegate: Rectangle {
                    required property var modelData
                    readonly property bool main: modelData.id === "close"
                    visible: main || dlg.info.path !== ""
                    width: bt.implicitWidth + 32; height: 32; radius: Theme.radiusMd
                    color: main ? (bm.containsMouse ? Qt.lighter(Theme.colorAccent, 1.08) : Theme.colorAccent) : (bm.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06))
                    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Text { id: bt; anchors.centerIn: parent; text: modelData.label; color: main ? Theme.colorTextOnAccent : Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                    MouseArea {
                        id: bm; anchors.fill: parent; hoverEnabled: true
                        onClicked: if (main) dlg.close(); else { clip.selectAll(); clip.copy(); copied.restart() }
                        Accessible.role: Accessible.Button; Accessible.name: modelData.label
                    }
                }
            }
        }
    }
}
