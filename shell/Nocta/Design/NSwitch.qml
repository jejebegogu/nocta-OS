// Schalter: Spur 36×20, Glasperle als Knopf.
// Bewegung (DESIGN.md, Bewegungsprinzipien): beim Umschalten läuft die führende Kante des
// Knopfs zuerst los, die hintere zieht nach – der Knopf dehnt sich kurz. Die Akzentfarbe
// fließt vom linken Rand hinter dem Knopf her ein (langsamer als der Knopf). Hover hebt den
// Knopf leicht an, Drücken macht ihn breiter.
import QtQuick
import QtQuick.Templates as T

T.Switch {
    id: c
    implicitWidth: 36
    implicitHeight: 20
    focusPolicy: Qt.StrongFocus

    indicator: Item {
        id: ind
        anchors.fill: parent
        opacity: c.enabled ? 1 : 0.4
        readonly property real pad: 2
        readonly property real knob: height - 2 * pad
        // Kanten des Knopfs (werden getrennt animiert → Stretch)
        // Feste Werte statt Bindungen: beim Umschalten werden sie gezielt animiert, damit die
        // Richtung stimmt; eine Bindung würde die noch nicht bewegte Kante springen lassen.
        property real leftEdge: 0
        property real rightEdge: 0
        // Rand der Akzentfüllung (läuft hinter dem Knopf her)
        property real fillEdge: 0
        property bool ready: false
        function snap() {
            move.stop();
            leftEdge = c.checked ? width - pad - knob : pad;
            rightEdge = c.checked ? width - pad : pad + knob;
            fillEdge = c.checked ? width : height;
        }
        onWidthChanged: snap()
        Component.onCompleted: { snap(); ready = true }
        Connections {
            target: c
            function onCheckedChanged() {
                if (!ind.ready || ind.width <= 0) { ind.snap(); return; }
                const right = c.checked;
                lead.target = ind; lead.property = right ? "rightEdge" : "leftEdge";
                lead.to = right ? ind.width - ind.pad : ind.pad;
                trail.target = ind; trail.property = right ? "leftEdge" : "rightEdge";
                trail.to = right ? ind.width - ind.pad - ind.knob : ind.pad + ind.knob;
                fill.to = right ? ind.width : ind.height;
                move.restart();
            }
        }
        ParallelAnimation {
            id: move
            NumberAnimation { id: lead; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
            SequentialAnimation {
                PauseAnimation { duration: Theme.durationInstant / 2 }
                NumberAnimation { id: trail; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
            }
            NumberAnimation { id: fill; target: ind; property: "fillEdge"; duration: Theme.durationSlow + Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
        }

        Rectangle { // Spur
            anchors.fill: parent
            radius: height / 2
            color: Theme.colorSurfaceSunken
            border.width: 1
            border.color: c.visualFocus ? Theme.colorFocusRing : Theme.colorBorder
            clip: true
            Rectangle { // Akzentfüllung, fließt von links ein
                height: parent.height; radius: height / 2
                width: ind.fillEdge
                color: Theme.colorAccent
                opacity: Math.min(1, (ind.fillEdge - ind.height) / Math.max(1, ind.width - ind.height) * 1.6)
            }
        }
        Rectangle { // Knopf
            property real grow: c.pressed ? 4 : 0
            Behavior on grow { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            property real lift: c.hovered ? 1 : 0
            x: c.checked ? ind.leftEdge - grow : ind.leftEdge
            width: ind.rightEdge - ind.leftEdge + grow
            y: ind.pad - lift
            height: ind.knob; radius: height / 2
            color: Theme.colorTextPrimary
            border.width: 1
            border.color: Theme.colorEdgeDark
            Behavior on y { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        }
    }
}
