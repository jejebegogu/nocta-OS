import QtQuick
import Nocta.Design
Item {
    id: t
    property string text
    property string tip
    property bool on
    signal flip(bool on)
    implicitWidth: 42 + label.implicitWidth; implicitHeight: 26
    Accessible.role: Accessible.CheckBox; Accessible.name: text; Accessible.checked: on
    Rectangle { id: track; anchors.verticalCenter: parent.verticalCenter; width: 34; height: 20; radius: 10; color: t.on ? Theme.colorAccent : "#2effffff"; Behavior on color { ColorAnimation { duration: Theme.durationFast } }
        Rectangle { y: 2; x: t.on ? 16 : 2; width: 16; height: 16; radius: 8; color: t.on ? Theme.colorTextOnAccent : "white"; Behavior on x { NumberAnimation { duration: Theme.durationFast } } } }
    Txt { id: label; x: 42; width: parent.width - 42; height: parent.height; text: t.text; elide: Text.ElideRight; color: Theme.colorTextSecondary }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { win.calm(); t.flip(!t.on) } }
    Tip { on: m.containsMouse; text: t.tip }
}
