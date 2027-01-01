// Gerade Linie zwischen zwei Punkten
import QtQuick
Rectangle {
    property real x1; property real y1; property real x2; property real y2
    property real thick: 4
    width: Math.hypot(x2 - x1, y2 - y1) + thick; height: thick; radius: thick / 2
    x: x1 - thick / 2; y: y1 - thick / 2
    transformOrigin: Item.Left
    transform: Rotation { origin { x: thick / 2; y: thick / 2 } angle: Math.atan2(y2 - y1, x2 - x1) * 180 / Math.PI }
    antialiasing: true
}
