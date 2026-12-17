// Schalter: Spur 36×20, Glasperle als Knopf (wie im Mitteilungszentrum).
import QtQuick
import QtQuick.Templates as T

T.Switch {
    id: c
    implicitWidth: 36
    implicitHeight: 20
    focusPolicy: Qt.StrongFocus
    indicator: Rectangle {
        anchors.fill: parent
        radius: height / 2
        color: c.checked ? Theme.colorAccent : Theme.colorSurfaceSunken
        border.width: 1
        border.color: c.visualFocus ? Theme.colorFocusRing : (c.checked ? "transparent" : Theme.colorBorder)
        opacity: c.enabled ? 1 : 0.4
        Behavior on color { ColorAnimation { duration: Theme.durationFast } }
        Rectangle {
            width: 16; height: 16; radius: 8
            y: 2
            x: c.checked ? parent.width - width - 2 : 2
            color: "#ffffff"
            border.width: 1
            border.color: Theme.colorEdgeDark
            Behavior on x { NumberAnimation { duration: Theme.durationFast; easing.type: Easing.OutCubic } }
        }
    }
}
