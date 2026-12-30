import QtQuick
import Nocta.Design
Rectangle {
    id: c
    property string text
    property bool off
    property color tone: Theme.colorAccent
    property real strength: 0.15
    property bool closable: true
    property bool clickable
    property string dot
    signal close()
    signal hit()
    implicitWidth: r.implicitWidth + (closable ? 12 : 16); implicitHeight: 22; radius: 7
    color: Qt.alpha(tone, strength); opacity: off ? 0.42 : 1
    Row {
        id: r; x: 8; height: parent.height; spacing: 3
        CostDot { kind: c.dot; visible: c.dot !== ""; anchors.verticalCenter: parent.verticalCenter }
        Txt { text: c.text; font.pixelSize: 12; height: parent.height
            MouseArea { anchors.fill: parent; enabled: c.clickable; cursorShape: c.clickable ? Qt.PointingHandCursor : Qt.ArrowCursor; onClicked: c.hit() } }
        Item { visible: c.closable; width: 16; height: parent.height
            Glyph { anchors.centerIn: parent; width: 11; height: 11; name: "x"; color: xm.containsMouse ? Theme.colorDanger : Theme.colorTextTertiary }
            MouseArea { id: xm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: c.close() }
            Accessible.role: Accessible.Button; Accessible.name: "Remove " + c.text }
    }
}
