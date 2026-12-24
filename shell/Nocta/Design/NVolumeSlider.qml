// Lautstärkeregler bis 150 %: wie NSlider, dazu eine Raste bei 100 % (feiner Strich, ±3 % Fang)
// und über 100 % färbt sich nur der überstehende Teil der Füllung in Warnfarbe (D-048).
import QtQuick
import QtQuick.Templates as T

T.Slider {
    id: c
    implicitWidth: 240
    implicitHeight: 24
    from: 0
    to: 1.5
    stepSize: 0.01
    focusPolicy: Qt.StrongFocus
    // Fangbereich der Raste: zwischen 97 und 103 % bleibt der Regler auf 100 %
    readonly property real detent: 1.0
    readonly property real catchRange: 0.03
    function snapped(v) { return (to > detent && Math.abs(Math.round(v * 100) - Math.round(detent * 100)) <= Math.round(catchRange * 100)) ? detent : v }
    onMoved: if (value !== snapped(value)) value = snapped(value)
    readonly property real detentPos: (detent - from) / (to - from)
    background: Item {
        x: c.leftPadding; y: c.topPadding + c.availableHeight / 2 - 3
        width: c.availableWidth; height: 6
        Rectangle { anchors.fill: parent; radius: 3; color: Theme.colorSurfaceSunken; border.width: 1; border.color: Theme.colorEdgeDark }
        // Füllung bis höchstens 100 %
        Rectangle {
            width: Math.min(c.visualPosition, c.detentPos) * parent.width; height: parent.height; radius: 3; color: Theme.colorAccent
            Behavior on width { enabled: !c.pressed; NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        }
        // Überstand über 100 % in Warnfarbe
        Rectangle {
            visible: c.visualPosition > c.detentPos
            x: c.detentPos * parent.width - 3
            width: Math.max(0, (c.visualPosition - c.detentPos) * parent.width) + 3; height: parent.height; radius: 3
            color: Theme.colorWarning
        }
        // Raste: kurzer, dezenter Strich
        Rectangle {
            visible: c.to > c.detent
            x: c.detentPos * parent.width - 0.5; y: -4
            width: 1; height: parent.height + 8
            color: Theme.colorTextTertiary
        }
    }
    handle: Rectangle {
        x: c.leftPadding + c.visualPosition * (c.availableWidth - width)
        Behavior on x { enabled: !c.pressed; NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        y: c.topPadding + c.availableHeight / 2 - height / 2
        width: 18; height: 18; radius: 9
        color: "#ffffff"
        border.width: c.visualFocus ? 2 : 1
        border.color: c.visualFocus ? Theme.colorFocusRing : Theme.colorEdgeDark
        scale: c.pressed ? 1.18 : (c.hovered ? 1.08 : 1)
        Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        Rectangle {
            z: -1; anchors.centerIn: parent; anchors.verticalCenterOffset: 1.5
            width: parent.width + 2; height: parent.height + 2; radius: width / 2
            color: Theme.colorBelly
        }
    }
}
