// Runder Knopf zum Probehören
import QtQuick
import Nocta.Design

Rectangle {
    id: b
    signal clicked()
    width: 28; height: 28; radius: 14
    activeFocusOnTab: true
    Keys.onReturnPressed: b.clicked()
    Keys.onSpacePressed: b.clicked()
    color: ma.containsMouse ? Theme.colorAccentSubtle : Qt.rgba(1, 1, 1, 0.06)
    border.width: activeFocus ? 2 : 1
    border.color: activeFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft
    scale: ma.pressed ? 0.88 : 1
    Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
    Canvas {
        anchors.centerIn: parent; anchors.horizontalCenterOffset: 1
        width: 10; height: 12
        onPaint: {
            const g = getContext("2d"); g.reset();
            g.fillStyle = Theme.colorAccent;
            g.beginPath(); g.moveTo(0.5, 0.5); g.lineTo(9.5, 6); g.lineTo(0.5, 11.5); g.closePath(); g.fill();
        }
    }
    MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; onClicked: b.clicked() }
}
