// Scrollleiste am Rand des Blatts. Zur Seite gezogen wechselt sie den Rand, damit sie nicht unter der
// schreibenden Hand liegt. Finger und Stift fassen nur den Griff an, die Maus darf auch daneben klicken.
import QtQuick
import Nocta.Design

Item {
    id: r
    property var canvas
    property var app
    property var panel // liegt über der Scrollleiste, also fängt sie daneben an
    readonly property bool atLeft: app.cfg.rail !== "right"
    property alias grip: grip
    visible: canvas.scrollSize < 0.995 && !canvas.infinite
    readonly property bool meets: panel.visible && !panel.upright && (atLeft ? panel.home.x < panel.leftEdge + width : panel.home.x + panel.goal.width > canvas.width - width)
    readonly property real above: meets && panel.place === "top" ? panel.home.y + panel.goal.height + 6 : 6
    readonly property real below: meets && panel.place === "bottom" ? canvas.height - panel.home.y + 6 : atLeft ? 6 : 44 // rechts unten steht die Seitenzahl
    x: atLeft ? panel.leftEdge : canvas.width - width
    y: above; width: 20; height: canvas.height - above - below
    Behavior on x { enabled: area.pressed; NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }

    Item {
        id: grip
        readonly property real least: Math.max(44, r.canvas.scrollSize * r.height)
        width: parent.width; height: least
        y: (r.height - height) * Math.min(1, r.canvas.scrollPosition / Math.max(0.0001, 1 - r.canvas.scrollSize))
        opacity: area.containsMouse || area.held ? 1 : 0.55
        Rectangle {
            x: r.atLeft ? 5 : parent.width - width - 5; width: area.held ? 8 : 5; height: parent.height; radius: width / 2
            color: area.held ? Theme.colorAccent : "#B08FA4A9"
        }
    }
    MouseArea {
        id: area
        anchors.fill: parent; hoverEnabled: true; preventStealing: true
        property bool held: false
        property bool touch: false
        property real off: 0
        property real was: 0
        function go(y) { r.canvas.scrollToFraction(Math.max(0, Math.min(1, y / Math.max(1, r.height - grip.height))) * (1 - (r.canvas.horizontal ? 0 : r.canvas.scrollSize))) }
        onPressed: (m) => {
            const on = m.y >= grip.y && m.y <= grip.y + grip.height, mouse = m.source === Qt.MouseEventNotSynthesized
            // Sonst geht die Berührung ans Blatt darunter
            if (!mouse && (!on || r.canvas.palmAt(r.mapToItem(r.canvas, m.x, m.y)))) { m.accepted = false; return }
            touch = !mouse; was = r.canvas.scrollPosition; held = true
            off = on ? m.y - grip.y : grip.height / 2
            if (!on) go(m.y - off)
        }
        onPositionChanged: (m) => {
            if (!held) return
            go(m.y - off)
            const x = mapToItem(r.canvas, m.x, m.y).x / r.canvas.width
            if (r.atLeft ? x > 0.6 : x < 0.4) r.app.set({ rail: r.atLeft ? "right" : "left" })
        }
        onReleased: held = false
        onCanceled: held = false
    }
    Connections { // Der Stift kommt: Was am Griff zieht, ist die Hand
        target: r.canvas
        function onPointerChanged() { if (area.held && area.touch && r.canvas.penOver) { area.held = false; r.canvas.scrollToFraction(area.was) } }
    }
}
