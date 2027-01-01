// Schieberegler
import QtQuick
import Nocta.Design
Item {
    id: s
    property real from: 0
    property real to: 1
    property real step: 0
    property real value
    property string tip
    signal slid(real v)
    implicitWidth: 120; implicitHeight: 24
    readonly property real k: Math.max(0, Math.min(1, (value - from) / (to - from)))
    Rectangle { anchors.verticalCenter: parent.verticalCenter; width: parent.width; height: 4; radius: 2; color: "#2effffff"
        Rectangle { width: parent.width * s.k; height: 4; radius: 2; color: Theme.colorAccent } }
    Rectangle { x: s.k * (s.width - 14); anchors.verticalCenter: parent.verticalCenter; width: 14; height: 14; radius: 7; color: "white"; scale: m.pressed ? 1.15 : 1 }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; preventStealing: true; cursorShape: Qt.PointingHandCursor
        function put(x) { let v = s.from + Math.max(0, Math.min(1, (x - 7) / (s.width - 14))) * (s.to - s.from); if (s.step) v = Math.round(v / s.step) * s.step; s.slid(v) }
        onPressed: e => put(e.x)
        onPositionChanged: e => { if (pressed) put(e.x) } }
    Tip { on: m.containsMouse && !m.pressed; text: s.tip }
}
