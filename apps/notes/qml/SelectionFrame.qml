// Rahmen um die Auswahl mit Griffen; Werkzeuge schweben darüber. Bewegt wird alles in C++,
// damit Halten und Handballen-Schutz auch hier gelten.
import QtQuick
import Nocta.Design

Item {
    id: s
    property var canvas
    property var app
    property var colorSheet
    anchors.fill: parent
    property alias tools: tools
    visible: canvas.selected
    readonly property rect box: canvas.selectionBox

    Item {
        x: s.box.x; y: s.box.y; width: s.box.width; height: s.box.height; rotation: s.canvas.selectionAngle
        Rectangle { // beim Greifen hebt sich die Auswahl
            anchors.fill: parent; anchors.margins: -1; color: s.canvas.selectionGrabbed ? "#1A5EE8D2" : "transparent"
            border.width: s.canvas.selectionGrabbed ? 2.5 : 1.5; border.color: s.canvas.cropping ? Theme.colorWarning : Theme.colorGlowLagoon; antialiasing: true
            Behavior on border.width { NumberAnimation { duration: Theme.durationHover } }
        }
        Repeater {
            model: s.canvas.cropping ? 8 : 4
            delegate: Rectangle {
                required property int index
                readonly property bool corner: index < 4
                readonly property bool side: index === 5 || index === 7
                antialiasing: true
                width: corner ? 14 : side ? 8 : 26; height: corner ? 14 : side ? 26 : 8; radius: corner ? 7 : 4
                x: [0, 1, 1, 0, 0.5, 1, 0.5, 0][index] * s.box.width - width / 2
                y: [0, 0, 1, 1, 0, 0.5, 1, 0.5][index] * s.box.height - height / 2
                color: "#ffffff"; border.width: 2; border.color: s.canvas.cropping ? "#c79a1c" : Theme.colorGlowLagoon
            }
        }
        Rectangle { visible: !s.canvas.cropping; x: s.box.width / 2 - 0.75; y: -24; width: 1.5; height: 24; color: Theme.colorGlowLagoon; antialiasing: true }
        Rectangle { visible: !s.canvas.cropping; x: s.box.width / 2 - 9; y: -39; width: 18; height: 18; radius: 9; color: "#ffffff"; border.width: 2; border.color: Theme.colorGlowLagoon
            Icon { anchors.centerIn: parent; width: 11; height: 11; name: "rotate"; color: Theme.colorGlowLagoon } }
    }
    Item {
        id: tools
        visible: s.canvas.selected && !s.canvas.selectionGrabbed
        width: row.implicitWidth + 12; height: 48
        Glass { canvas: s.canvas; radius: 24 }
        // Diagonale zählt, damit gedrehte Bilder nichts verdecken
        readonly property real reach: Math.abs(s.canvas.selectionAngle % 90) < 1 && Math.abs(s.canvas.selectionAngle % 180) < 1 ? s.box.height / 2 : Math.hypot(s.box.width, s.box.height) / 2
        readonly property real mid: s.box.y + s.box.height / 2
        x: Math.max(8 + s.canvas.insets.x, Math.min(s.width - width - 8 - s.canvas.insets.width, s.box.x + s.box.width / 2 - width / 2))
        y: mid + reach + 14 + height < s.height - s.canvas.insets.height ? mid + reach + 14 : Math.max(8 + s.canvas.insets.y, mid - reach - height - 48)
        Row {
            id: row; anchors.centerIn: parent
            TextButton { visible: s.canvas.cropping; label: qsTr("Fertig"); icon: "check"; main: true; onClicked: s.canvas.cropping ? s.canvas.setCropping(false) : 0 }
            IconButton { visible: s.canvas.selectedText; icon: "text"; tip: qsTr("Text bearbeiten"); onClicked: s.canvas.editSelection() }
            IconButton { visible: s.canvas.selectedImage && !s.canvas.cropping; icon: "crop"; tip: qsTr("Zuschneiden"); onClicked: s.canvas.setCropping(true) }
            IconButton { visible: !s.canvas.cropping; icon: "rotate"; tip: qsTr("Um 90° drehen"); onClicked: s.canvas.rotateSelection(90) }
            IconButton { visible: !s.canvas.selectedImage; icon: "gel"; tip: qsTr("Farbe ändern"); onClicked: s.colorSheet.start(s.canvas.penColor, (c) => s.canvas.recolorSelection(c)) }
            IconButton { visible: !s.canvas.cropping; icon: "front"; tip: qsTr("Nach vorn oder hinten"); property bool front: false; onClicked: { front = !front; s.canvas.raiseSelection(front) } }
            IconButton { visible: !s.canvas.cropping; icon: "cut"; tip: qsTr("Ausschneiden"); onClicked: s.canvas.cutSelection() }
            IconButton { visible: !s.canvas.cropping; icon: "copy"; tip: qsTr("Kopieren"); onClicked: s.canvas.copySelection() }
            IconButton { visible: !s.canvas.cropping; icon: "duplicate"; tip: qsTr("Verdoppeln"); onClicked: s.canvas.duplicateSelection() }
            IconButton { visible: !s.canvas.cropping; icon: "trash"; iconColor: Theme.colorDanger; tip: qsTr("Löschen"); onClicked: s.canvas.deleteSelection() }
        }
    }
}
