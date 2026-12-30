// „+1“ und „Use“ in den Pillen
import QtQuick
import Nocta.Design
Rectangle {
    id: b
    property string text
    property color tone: Theme.colorAccent
    property string dot
    property string tip
    signal hit()
    implicitWidth: r.implicitWidth + 18; implicitHeight: 28; radius: 14; anchors.verticalCenter: parent ? parent.verticalCenter : undefined
    color: m.containsMouse ? tone : "#17ffffff"
    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    Accessible.role: Accessible.Button; Accessible.name: tip || text
    Accessible.onPressAction: hit()
    Row { id: r; anchors.centerIn: parent; spacing: 6
        CostDot { kind: b.dot; visible: b.dot !== "" && !m.containsMouse; anchors.verticalCenter: parent.verticalCenter }
        Txt { text: b.text; font { pixelSize: 12; weight: Font.DemiBold } color: m.containsMouse ? "#10201a" : b.tone } }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: b.hit() }
    Tip { on: m.containsMouse; text: b.tip }
}
