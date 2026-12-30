// Gestrichelte Fläche für eine neue Zeile
import QtQuick
import Nocta.Design
Item {
    id: a
    property string text: "+"
    signal hit()
    implicitHeight: 30
    Rectangle { anchors.fill: parent; radius: 10; color: m.containsMouse ? Qt.alpha(Theme.colorAccent, 0.08) : "transparent"; Behavior on color { ColorAnimation { duration: Theme.durationHover } } }
    Dashes { anchors.fill: parent; color: m.containsMouse ? Theme.colorAccent : "#3dffffff" }
    Txt { anchors.centerIn: parent; text: a.text; color: m.containsMouse ? Theme.colorAccent : Theme.colorTextTertiary }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: a.hit() }
    Accessible.role: Accessible.Button; Accessible.name: text === "+" ? "Add" : text
    Accessible.onPressAction: hit()
}
