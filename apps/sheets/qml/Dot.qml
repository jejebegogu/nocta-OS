// Runder oder eckiger Schalter (Übung, Todesrettung)
import QtQuick
import Nocta.Design
Rectangle {
    id: d
    property bool on
    property bool bad
    property bool square
    property string tip
    signal hit()
    readonly property color tone: bad ? Theme.colorDanger : Theme.colorAccent
    implicitWidth: 13; implicitHeight: 13; radius: square ? 4 : 6.5
    color: on ? tone : "transparent"
    border { width: 1.5; color: on || m.containsMouse ? tone : Theme.colorTextTertiary }
    scale: m.containsMouse ? 1.2 : 1
    Behavior on scale { NumberAnimation { duration: Theme.durationHover } }
    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    Accessible.role: Accessible.CheckBox; Accessible.name: tip; Accessible.checked: on
    Accessible.onPressAction: hit()
    MouseArea { id: m; anchors { fill: parent; margins: -3 } hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: d.hit() }
    Tip { on: m.containsMouse; text: d.tip }
}
