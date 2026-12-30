// Knopf in Pillenform; kind: "", "primary", "danger"; dot: Farbe der Kosten ("a", "b", "r")
import QtQuick
import Nocta.Design
Rectangle {
    id: b
    property string text
    property string kind
    property string dot
    property string tip
    property bool small
    signal hit()
    implicitWidth: row.implicitWidth + (small ? 20 : 30); implicitHeight: small ? 25 : 32
    radius: height / 2
    opacity: enabled ? 1 : 0.4
    color: kind === "primary" ? (m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent) : kind === "danger" ? Qt.alpha(Theme.colorDanger, m.containsMouse ? 0.26 : 0.14) : Qt.rgba(1, 1, 1, m.containsMouse ? 0.17 : 0.09)
    scale: m.pressed ? 0.96 : 1
    transform: Translate { y: m.containsMouse && !m.pressed ? -1 : 0; Behavior on y { NumberAnimation { duration: Theme.durationHover } } }
    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    Behavior on scale { NumberAnimation { duration: Theme.durationPress } }
    border { width: activeFocus ? 2 : 0; color: Theme.colorFocusRing }
    activeFocusOnTab: true
    Accessible.role: Accessible.Button; Accessible.name: text
    Accessible.onPressAction: hit()
    Keys.onReturnPressed: hit()
    Keys.onSpacePressed: hit()
    Row {
        id: row
        anchors.centerIn: parent; spacing: 6
        CostDot { kind: b.dot; visible: b.dot !== ""; anchors.verticalCenter: parent.verticalCenter }
        Txt { text: b.text; font.pixelSize: b.small ? 12 : 13; font.weight: b.kind === "primary" ? Font.DemiBold : Font.Medium; color: b.kind === "primary" ? Theme.colorTextOnAccent : b.kind === "danger" ? Theme.colorDanger : Theme.colorTextPrimary }
    }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: b.hit() }
    Tip { on: m.containsMouse; text: b.tip }
}
