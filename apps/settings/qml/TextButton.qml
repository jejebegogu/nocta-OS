// Kleiner Textknopf für Einstellungszeilen
import QtQuick
import Nocta.Design

Rectangle {
    id: b
    property string text: ""
    property bool primary: false
    property bool danger: false
    signal clicked()
    implicitWidth: label.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 30
    width: implicitWidth; height: implicitHeight
    radius: Theme.radiusMd
    opacity: enabled ? 1 : 0.45
    activeFocusOnTab: true
    Keys.onReturnPressed: b.clicked()
    Keys.onSpacePressed: b.clicked()
    color: primary ? (ma.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
                   : (ma.pressed ? Theme.colorStatePressed : Qt.rgba(1, 1, 1, ma.containsMouse ? 0.10 : 0.06))
    border.width: activeFocus ? 2 : 1
    border.color: activeFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft
    scale: ma.pressed ? 0.97 : 1
    Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    Text {
        id: label
        anchors.centerIn: parent; text: b.text
        color: b.primary ? Theme.colorTextOnAccent : (b.danger ? Theme.colorDanger : Theme.colorTextPrimary)
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
    }
    MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; onClicked: b.clicked() }
}
