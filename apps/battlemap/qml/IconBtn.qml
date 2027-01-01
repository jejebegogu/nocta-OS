import QtQuick
import Nocta.Design
Rectangle {
    id: b
    property string name
    property string tip
    property bool on
    property bool danger
    property real size: 28
    property color tint: on ? Theme.colorAccent : Theme.colorTextSecondary
    signal hit()
    implicitWidth: size; implicitHeight: size; radius: Theme.radiusSm
    opacity: enabled ? 1 : 0.35
    color: m.containsMouse ? (danger ? Qt.alpha(Theme.colorDanger, 0.25) : Qt.rgba(1, 1, 1, 0.12)) : on ? Theme.colorAccentSubtle : "transparent"
    scale: m.pressed ? 0.92 : 1
    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    Behavior on scale { NumberAnimation { duration: Theme.durationPress } }
    Accessible.role: Accessible.Button; Accessible.name: tip; Accessible.onPressAction: hit()
    Glyph { anchors.centerIn: parent; name: b.name; color: m.containsMouse && b.danger ? Theme.colorDanger : m.containsMouse && !b.on ? Theme.colorTextPrimary : b.tint; width: Math.round(b.size * 0.6); height: width }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { win.calm(); b.hit() } }
    Tip { on: m.containsMouse && !m.pressed; text: b.tip }
}
