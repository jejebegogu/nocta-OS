// Farbfeld für die Zeigerfarbe: kleiner Pfeil in der Farbe auf runder Glasfläche, Auswahlring
// in Akzentfarbe. picked() beim Antippen.
import QtQuick
import Nocta.Design

Item {
    id: sw
    property color fillTop: "white"
    property color fillBottom: "white"
    property color ring: "black"
    property bool thick: false
    property bool selected: false
    property string label: ""
    signal picked()
    width: 34; height: 34
    Accessible.role: Accessible.RadioButton; Accessible.name: label; Accessible.checked: selected

    Rectangle {
        anchors.fill: parent; radius: width / 2
        color: ma.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.05)
        border.width: sw.selected ? 2 : 1
        border.color: sw.selected ? Theme.colorAccent : Theme.colorEdgeLightSoft
        Behavior on border.color { ColorAnimation { duration: Theme.durationHover } }
        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    }
    // Pfeil wie der Nocta-Zeiger (vereinfachte Form; Canvas, QtQuick.Shapes ist nicht im Image)
    Canvas {
        id: cv
        anchors.centerIn: parent; anchors.horizontalCenterOffset: 1
        width: 18; height: 22
        scale: ma.pressed ? 0.88 : (ma.containsMouse ? 1.08 : 1)
        Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        onPaint: {
            const c = getContext("2d");
            c.reset();
            c.beginPath();
            const pts = [[3, 2], [15, 13.5], [9.6, 14], [12.4, 19.6], [10, 20.6], [7.2, 15], [3, 18.6]];
            c.moveTo(pts[0][0], pts[0][1]);
            for (let k = 1; k < pts.length; k++) c.lineTo(pts[k][0], pts[k][1]);
            c.closePath();
            const g = c.createLinearGradient(0, 2, 0, 21);
            g.addColorStop(0, sw.fillTop); g.addColorStop(1, sw.fillBottom);
            c.lineJoin = "round";
            c.lineWidth = sw.thick ? 2.6 : 1.5;
            c.strokeStyle = sw.ring;
            c.stroke();
            c.fillStyle = g;
            c.fill();
        }
    }
    onFillTopChanged: cv.requestPaint()
    onFillBottomChanged: cv.requestPaint()
    onRingChanged: cv.requestPaint()
    MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: sw.picked() }
}
