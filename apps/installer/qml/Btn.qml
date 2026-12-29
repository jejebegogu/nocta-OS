// Knopf des Installers: kind "primary" (Akzent), "danger" (rot) oder "ghost" (Glas).
import QtQuick
import Nocta.Design

Rectangle {
    id: b
    property string text
    property string kind: "primary"
    signal clicked()
    implicitWidth: label.implicitWidth + 2 * Theme.spacingXl
    implicitHeight: 34
    radius: height / 2 // Pille wie alle Knöpfe (DESIGN.md)
    opacity: enabled ? 1 : 0.4
    readonly property color base: kind === "primary" ? Theme.colorAccent : kind === "danger" ? Theme.colorDanger : Qt.rgba(1, 1, 1, 0.07)
    color: kind === "ghost"
        ? (ma.pressed ? Theme.colorStatePressed : ma.containsMouse ? Qt.rgba(1, 1, 1, 0.12) : base)
        : (ma.pressed ? Qt.darker(base, 1.15) : ma.containsMouse ? Qt.lighter(base, 1.08) : base)
    border.width: kind === "ghost" || activeFocus ? 1 : 0
    border.color: activeFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft
    scale: ma.pressed ? 0.97 : 1
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    Behavior on opacity { NumberAnimation { duration: Theme.durationFast } }
    activeFocusOnTab: true
    Keys.onReturnPressed: if (enabled) clicked()
    Keys.onSpacePressed: if (enabled) clicked()
    Text {
        id: label
        anchors.centerIn: parent
        text: b.text
        color: b.kind === "primary" ? Theme.colorTextOnAccent : b.kind === "danger" ? Theme.colorTextOnDanger : Theme.colorTextPrimary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
    }
    MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; enabled: b.enabled; cursorShape: Qt.PointingHandCursor; onClicked: b.clicked() }
}
