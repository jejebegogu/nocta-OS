import QtQuick
import Nocta.Design
Item {
    id: s
    property bool on
    signal hit()
    implicitWidth: row.implicitWidth + 8; implicitHeight: 20
    Row {
        id: row; x: 4; anchors.verticalCenter: parent.verticalCenter; spacing: 6
        Rectangle { width: 24; height: 14; radius: 7; anchors.verticalCenter: parent.verticalCenter; color: s.on ? Qt.alpha(Theme.colorAccent, 0.4) : "#29ffffff"
            Rectangle { width: 10; height: 10; radius: 5; y: 2; x: s.on ? 12 : 2; color: s.on ? Theme.colorAccent : Theme.colorTextSecondary; Behavior on x { NumberAnimation { duration: Theme.durationHover } } } }
        Txt { text: s.on ? "On" : "Off"; font { pixelSize: 12; weight: Font.DemiBold } color: s.on ? Theme.colorAccent : Theme.colorTextSecondary }
    }
    Accessible.role: Accessible.CheckBox; Accessible.name: "Switch by hand"; Accessible.checked: on
    Accessible.onPressAction: hit()
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: s.hit() }
    Tip { on: m.containsMouse; text: "Switch by hand" }
}
