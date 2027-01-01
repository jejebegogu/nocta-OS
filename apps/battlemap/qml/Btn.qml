// Knopf in Pillenform; kind: "", "primary", "danger"
import QtQuick
import Nocta.Design
Rectangle {
    id: b
    property string text
    property string kind
    property string glyph
    property string tip
    property bool on
    property bool small
    signal hit()
    implicitWidth: (glyph ? (small ? 14 : 16) + (text ? 6 : 0) : 0) + (text ? Math.ceil(label.implicitWidth) : 0) + (small ? 18 : 26); implicitHeight: small ? 26 : 32; radius: height / 2
    opacity: enabled ? 1 : 0.4
    color: kind === "primary" ? (m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent) : kind === "danger" ? Qt.alpha(Theme.colorDanger, m.containsMouse ? 0.28 : 0.15) : on ? Qt.alpha(Theme.colorAccent, 0.25) : Qt.rgba(1, 1, 1, m.containsMouse ? 0.17 : 0.09)
    scale: m.pressed ? 0.96 : 1
    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    Behavior on scale { NumberAnimation { duration: Theme.durationPress } }
    readonly property color ink: kind === "primary" ? Theme.colorTextOnAccent : kind === "danger" ? Theme.colorDanger : on ? Theme.colorAccent : Theme.colorTextPrimary
    Accessible.role: Accessible.Button; Accessible.name: text; Accessible.onPressAction: hit()
    Row { id: row; anchors.centerIn: parent; spacing: 6
        Glyph { visible: b.glyph !== ""; name: b.glyph; color: b.ink; anchors.verticalCenter: parent.verticalCenter; width: b.small ? 14 : 16; height: width }
        Txt { id: label; visible: b.text !== ""; text: b.text; font.pixelSize: b.small ? 12 : 13; font.weight: b.kind === "primary" ? Font.DemiBold : Font.Medium; color: b.ink; width: Math.min(implicitWidth, Math.max(0, b.width - (b.small ? 14 : 20) - (b.glyph ? (b.small ? 20 : 22) : 0))); elide: Text.ElideRight } }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { win.calm(); b.hit() } }
    Tip { on: m.containsMouse && !m.pressed; text: b.tip }
}
