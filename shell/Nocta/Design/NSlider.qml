// Regler: Spur 6 px surface-sunken, Füllung accent, Knopf als weiße Glasperle 18 px.
import QtQuick
import QtQuick.Templates as T

T.Slider {
    id: c
    implicitWidth: 240
    implicitHeight: 24
    focusPolicy: Qt.StrongFocus
    background: Item {
        x: c.leftPadding; y: c.topPadding + c.availableHeight / 2 - 3
        width: c.availableWidth; height: 6
        Rectangle { anchors.fill: parent; radius: 3; color: Theme.colorSurfaceSunken; border.width: 1; border.color: Theme.colorEdgeDark }
        Rectangle {
            width: c.visualPosition * parent.width; height: parent.height; radius: 3; color: Theme.colorAccent
            // Wertänderung von außen (z. B. Lautstärketaste) gleitet statt zu springen
            Behavior on width { enabled: !c.pressed; NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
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
        // Perle wächst beim Anfassen etwas (Feder), beim Loslassen zurück
        scale: c.pressed ? 1.18 : (c.hovered ? 1.08 : 1)
        Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        Rectangle { // weicher Kontaktschatten
            z: -1; anchors.centerIn: parent; anchors.verticalCenterOffset: 1.5
            width: parent.width + 2; height: parent.height + 2; radius: width / 2
            color: Theme.colorBelly
        }
    }
}
