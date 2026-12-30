// Kleiner Symbolknopf; name wählt die Zeichnung
import QtQuick
import Nocta.Design
Rectangle {
    id: b
    property string name
    property string tip
    property bool on
    property bool danger
    property real size: 24
    signal hit()
    implicitWidth: size; implicitHeight: size; radius: 7
    color: m.containsMouse ? (danger ? Theme.colorDanger : Qt.rgba(1, 1, 1, 0.1)) : on ? Qt.alpha(Theme.colorAccent, 0.16) : "transparent"
    readonly property color ink: m.containsMouse ? (danger ? Theme.colorTextOnDanger : on || accent ? Theme.colorAccent : Theme.colorTextPrimary) : on || accent ? Theme.colorAccent : Theme.colorTextTertiary
    property bool accent
    scale: m.pressed ? 0.92 : m.containsMouse ? 1.1 : 1
    Behavior on scale { NumberAnimation { duration: Theme.durationHover } }
    Accessible.role: Accessible.Button; Accessible.name: tip
    Accessible.onPressAction: hit()
    Glyph { anchors.centerIn: parent; name: b.name; color: b.ink; width: b.size * 0.66; height: width }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: b.hit() }
    Tip { on: m.containsMouse; text: b.tip }
}
