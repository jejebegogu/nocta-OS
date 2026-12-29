// Knopf in den Kürzel- und Terminal-Einstellungen
import QtQuick
import Nocta.Design

Rectangle {
    id: act
    property string text
    property bool primary: false
    property bool danger: false
    signal clicked()
    implicitWidth: t.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 34; radius: height / 2 // Pille wie alle Knöpfe (DESIGN.md)
    opacity: enabled ? 1 : 0.45
    color: primary ? (m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
         : (m.pressed ? Theme.colorStatePressed : m.containsMouse ? Qt.rgba(1, 1, 1, 0.12) : Qt.rgba(1, 1, 1, 0.07))
    border.width: primary ? 0 : 1; border.color: Theme.colorEdgeLightSoft
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    Text {
        id: t; anchors.centerIn: parent; text: act.text
        color: act.primary ? Theme.colorTextOnAccent : act.danger ? Theme.colorDanger : Theme.colorTextPrimary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
    }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; enabled: act.enabled; cursorShape: Qt.PointingHandCursor; onClicked: act.clicked() }
}
