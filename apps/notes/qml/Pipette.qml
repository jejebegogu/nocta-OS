// Pipette: Lupe über dem Blatt, antippen nimmt die Farbe unter der Mitte. Mit dem Finger ziehen und
// loslassen geht auch, die Lupe steht dann über der Hand.
import QtQuick
import Nocta.Design
import Nocta.Notes

Item {
    id: p
    property var canvas
    property var done
    property point spot: Qt.point(-100, -100)
    property string color: ""
    anchors.fill: parent
    visible: false
    function start(f) { done = f; color = ""; spot = Qt.point(-100, -100); visible = true }
    function close() { visible = false }
    MouseArea {
        anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton
        cursorShape: Qt.CrossCursor
        function look(m) { p.spot = Qt.point(m.x, m.y); p.color = p.canvas.colorAt(p.spot) }
        onPositionChanged: (m) => look(m)
        onPressed: (m) => look(m)
        onReleased: (m) => {
            look(m)
            if (m.button === Qt.RightButton) return p.close()
            if (p.color === "") return // neben dem Blatt: weiter suchen
            p.close(); p.done(p.color)
        }
        onWheel: (w) => w.accepted = true
    }
    Item {
        visible: p.spot.x >= 0
        width: 118; height: 118
        x: Math.max(6, Math.min(p.width - width - 6, p.spot.x - width / 2))
        y: p.spot.y > height + 60 ? p.spot.y - height - 34 : p.spot.y + 44
        Glass { canvas: p.canvas; radius: 60 }
        Rectangle { anchors.fill: parent; anchors.margins: 5; radius: width / 2; color: p.color || "transparent"; antialiasing: true }
        LensItem { anchors.fill: parent; anchors.margins: 13; canvas: p.canvas; spot: p.spot }
        Item {
            anchors.horizontalCenter: parent.horizontalCenter; y: parent.height - 14; width: hex.implicitWidth + 22; height: 26
            Glass { canvas: p.canvas; radius: 13; at: Qt.point(p.spot.x, p.spot.y) }
            Label { id: hex; anchors.centerIn: parent; text: p.color || qsTr("Neben dem Blatt"); font.family: p.color ? Theme.fontFamilyMono : Theme.fontFamily }
        }
    }
}
