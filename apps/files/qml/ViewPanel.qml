// Sortieren und Filtern (D-201): Glasplatte unter dem Knopf in der Werkzeugleiste, für Dateien und
// Dateiauswahl. Jede Wahl gilt sofort; Klick daneben oder Escape schließt.
import QtQuick
import Nocta.Design

Item {
    id: p
    required property var view           // FileView
    property bool types: true            // Dateiauswahl: Den Typ gibt schon die App vor
    property real edgeX: 0               // Rand des Knopfs im Fenster
    property real edgeY: 0
    property var endings: []
    signal closed()
    anchors.fill: parent
    visible: false
    Keys.onEscapePressed: close()

    function open(button) {
        const at = button.mapToItem(parent, button.width, button.height)
        edgeX = at.x; edgeY = at.y + 6
        endings = types ? view.endings() : []
        visible = true; show.restart(); forceActiveFocus()
    }
    function close() { if (!visible) return; visible = false; closed() }

    ParallelAnimation {
        id: show
        NumberAnimation { target: card; property: "scale"; from: 0.94; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        NumberAnimation { target: card; property: "opacity"; from: 0; to: 1; duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
    }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; onPressed: p.close(); onWheel: (w) => w.accepted = true }

    component Head: Text {
        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
        font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
    }
    component Chip: Rectangle {
        id: chip
        property string label
        property bool on: false
        signal picked()
        width: ct.implicitWidth + 22; height: 28; radius: 14
        color: on ? Theme.colorAccent : cm.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06)
        border.width: on ? 0 : 1; border.color: Theme.colorEdgeLightSoft
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Text { id: ct; anchors.centerIn: parent; text: chip.label; textFormat: Text.PlainText; color: chip.on ? Theme.colorTextOnAccent : Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.Medium }
        MouseArea { id: cm; anchors.fill: parent; hoverEnabled: true; onClicked: chip.picked() }
        Accessible.role: Accessible.RadioButton; Accessible.name: label; Accessible.checked: on
    }

    Rectangle {
        id: card
        x: Math.max(8, Math.min(p.edgeX - width, p.width - width - 8)); y: p.edgeY
        width: Math.min(388, p.width - 16); height: Math.min(col.implicitHeight + 28, p.height - y - 8)
        transformOrigin: Item.TopRight
        radius: Theme.radiusLg; color: "#F21E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
        Flickable {
            anchors.fill: parent; anchors.margins: 14
            contentHeight: col.implicitHeight; clip: true; interactive: contentHeight > height; boundsBehavior: Flickable.StopAtBounds
            Column {
                id: col
                width: parent.width; spacing: 8
                Head { text: qsTr("Sortieren") }
                Flow {
                    width: parent.width; spacing: 6
                    Repeater {
                        model: p.view.sorts()
                        delegate: Chip {
                            required property var modelData
                            on: p.view.sortKey === modelData.id
                            label: modelData.label + (on ? (p.view.descending ? " ↓" : " ↑") : "")
                            onPicked: p.view.sortBy(modelData.id)
                        }
                    }
                }
                Text {
                    width: parent.width; wrapMode: Text.Wrap
                    text: p.view.direction(p.view.sortKey, p.view.descending) + qsTr(" · noch einmal antippen dreht um, gemerkt für diesen Ordner")
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                }
                Flow {
                    visible: p.view.byDate; width: parent.width
                    Chip { label: qsTr("Ordner zuerst"); on: p.view.foldersFirst; onPicked: p.view.foldersFirst = !on }
                }
                Head { visible: p.types; text: qsTr("Nur diese Art"); topPadding: 6 }
                Flow {
                    visible: p.types; width: parent.width; spacing: 6
                    Repeater {
                        model: p.types ? p.view.types() : []
                        delegate: Chip { required property var modelData; label: modelData.label; on: p.view.type === modelData.id; onPicked: p.view.type = on ? "" : modelData.id }
                    }
                }
                Head { visible: p.endings.length > 0; text: qsTr("Nur diese Endung"); topPadding: 6 }
                Flow {
                    visible: p.endings.length > 0; width: parent.width; spacing: 6
                    Repeater {
                        model: p.endings
                        delegate: Chip { required property var modelData; label: modelData.label; on: p.view.type === modelData.id; onPicked: p.view.type = on ? "" : modelData.id }
                    }
                }
                Head { text: qsTr("Neu oder geändert"); topPadding: 6 }
                Flow {
                    width: parent.width; spacing: 6
                    Repeater {
                        model: p.view.ages()
                        delegate: Chip { required property var modelData; label: modelData.label; on: p.view.age === modelData.id; onPicked: p.view.age = on ? "" : modelData.id }
                    }
                }
            }
        }
    }
}
