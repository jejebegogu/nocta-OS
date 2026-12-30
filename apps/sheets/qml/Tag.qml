// Umschaltbare kleine Pille
import QtQuick
import Nocta.Design
Rectangle {
    id: b
    property string text
    property bool on
    property string dot
    property string tip
    property bool flatten // eckiger, für Reihen wie Saves · Checks · Both
    property real size: 12
    signal hit()
    implicitWidth: row.implicitWidth + (flatten ? 12 : 22); implicitHeight: size + 12
    radius: flatten ? 7 : height / 2
    color: on ? Qt.alpha(Theme.colorAccent, m.containsMouse ? 0.32 : 0.24) : Qt.rgba(1, 1, 1, m.containsMouse ? 0.15 : 0.08)
    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    Accessible.role: Accessible.CheckBox; Accessible.name: text; Accessible.checked: on
    Accessible.onPressAction: hit()
    Row {
        id: row; anchors.centerIn: parent; spacing: 6
        CostDot { kind: b.dot; visible: b.dot !== ""; anchors.verticalCenter: parent.verticalCenter }
        Txt { text: b.text; font.pixelSize: b.size; font.weight: b.on ? Font.DemiBold : Font.Normal; color: b.on ? Theme.colorTextPrimary : Theme.colorTextSecondary }
    }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: b.hit() }
    Tip { on: m.containsMouse; text: b.tip }
}
