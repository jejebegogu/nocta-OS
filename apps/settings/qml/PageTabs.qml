// Reiter unter dem Seitentitel (D-232): Glasleiste, die Pille gleitet zum gewählten Reiter. Namen sind
// deutsch wie bei den Seiten, angezeigt wird qsTr(name). Pfeiltasten wechseln, wenn die Leiste den Fokus hat.
import QtQuick
import Nocta.Design

Rectangle {
    id: bar
    property var names: []
    property string current: ""
    readonly property int index: Math.max(0, names.indexOf(current))
    readonly property real cell: names.length ? (width - 2 * pad) / names.length : 0
    readonly property int pad: 3
    signal picked(string name)
    implicitHeight: 38; radius: Theme.radiusLg
    color: Qt.rgba(0, 0, 0, 0.16)
    border.width: 1; border.color: activeFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft
    activeFocusOnTab: true
    Accessible.role: Accessible.PageTabList
    Keys.onLeftPressed: if (index > 0) picked(names[index - 1])
    Keys.onRightPressed: if (index < names.length - 1) picked(names[index + 1])

    Rectangle {
        x: bar.pad + bar.index * bar.cell; y: bar.pad
        width: bar.cell; height: bar.height - 2 * bar.pad; radius: bar.radius - bar.pad
        color: Theme.colorStateSelected
        border.width: 1; border.color: Theme.colorEdgeLight
        Behavior on x { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    }
    Repeater {
        model: bar.names
        delegate: Item {
            id: tab
            required property string modelData
            required property int index
            readonly property bool sel: index === bar.index
            x: bar.pad + index * bar.cell; width: bar.cell; height: bar.height
            Accessible.role: Accessible.PageTab; Accessible.name: qsTr(modelData); Accessible.checked: sel
            Text {
                anchors.centerIn: parent; width: Math.min(implicitWidth, parent.width - 12); elide: Text.ElideRight
                text: qsTr(tab.modelData)
                color: tab.sel || ma.containsMouse ? Theme.colorTextPrimary : Theme.colorTextSecondary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: tab.sel ? Font.DemiBold : Font.Medium
                Behavior on color { ColorAnimation { duration: Theme.durationHover } }
            }
            MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: bar.picked(tab.modelData) }
        }
    }
}
