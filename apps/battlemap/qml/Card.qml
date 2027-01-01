// Schwebende Karte über der Map
import QtQuick
import Nocta.Design
Rectangle {
    radius: Theme.radiusLg; color: "#ee1b2731"
    border { width: 1; color: Theme.colorBorder }
    Rectangle { anchors { left: parent.left; right: parent.right; top: parent.top; margins: 1 } height: parent.radius; radius: parent.radius; gradient: Gradient { GradientStop { position: 0; color: "#1cffffff" } GradientStop { position: 1; color: "transparent" } } }
    Rectangle { z: -1; anchors { fill: parent; margins: -1; topMargin: 5; bottomMargin: -7 } radius: parent.radius + 2; color: "#50000000" }
    // Klicks und Rad auf der Karte gehen nicht an die Map darunter
    MouseArea { z: -1; anchors.fill: parent; acceptedButtons: Qt.AllButtons; hoverEnabled: true; onWheel: e => e.accepted = true; onClicked: win.calm() }
}
