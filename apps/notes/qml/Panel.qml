// Schwebende Werkzeuge über dem Blatt: oben die Stifte, darunter Farben und Dicken des gewählten.
// Am Griff gezogen folgt die Platte frei und legt sich beim Loslassen an den nächsten Rand,
// oben, unten, links oder rechts. An den Seiten stehen die Spalten nebeneinander.
import QtQuick
import Nocta.Design

Item {
    id: p
    property var app
    property var canvas
    property alias penbar: penbar
    property real leftEdge: 0            // Seitenübersicht ist ausgeklappt
    readonly property string place: app.cfg.bar.position
    readonly property bool upright: place === "left" || place === "right"
    readonly property real spot: app.cfg.bar.at
    readonly property real gap: 10
    readonly property real railLeft: app.cfg.rail !== "right" ? 14 : 0 // neben der Scrollleiste
    readonly property real railRight: 14 - railLeft
    readonly property real gripSize: 24
    property bool dragging: false
    property bool lively: false          // erst nach dem Öffnen bewegt sich etwas
    property point drag
    // Platz, den das Blatt zu Beginn frei lässt
    readonly property rect room: { const t = (upright ? width : height) + 2 * gap
        return place === "left" ? Qt.rect(goal.width + 2 * gap + railLeft, 0, 0, 0) : place === "right" ? Qt.rect(0, 0, goal.width + 2 * gap + railRight, 0)
            : place === "bottom" ? Qt.rect(0, 0, 0, goal.height + 2 * gap) : Qt.rect(0, goal.height + 2 * gap, 0, 0) }

    readonly property size goal: upright
        ? Qt.size(52 + penbar.column + 5, Math.min(parent.height - 2 * gap, Math.max(tools.wish + gripSize + 10, penbar.wish + 12)))
        : Qt.size(Math.min(parent.width - leftEdge - 2 * gap - 16, Math.max(tools.wish + 2 * gripSize + 12, penbar.wish + 28)), 103)
    function clamp(v, a, b) { return Math.max(a, Math.min(b, v)) }
    readonly property point home: upright
        ? Qt.point(place === "left" ? leftEdge + gap + railLeft : parent.width - goal.width - gap - railRight, clamp(spot * parent.height - goal.height / 2, gap, parent.height - goal.height - gap))
        : Qt.point(clamp(leftEdge + spot * (parent.width - leftEdge) - goal.width / 2, leftEdge + gap, parent.width - goal.width - gap), place === "top" ? gap : parent.height - goal.height - gap)
    width: goal.width; height: goal.height
    x: dragging ? drag.x : home.x
    y: dragging ? drag.y : home.y
    Behavior on x { enabled: p.lively && !p.dragging; NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
    Behavior on y { enabled: p.lively && !p.dragging; NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
    Behavior on width { enabled: p.lively && !p.upright; NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    scale: dragging ? 1.02 : 1
    Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
    Timer { id: calm; interval: 400; running: p.visible; onTriggered: p.lively = true }
    // Gedreht oder in der Größe geändert: gleich am neuen Platz stehen, nicht quer durchs Bild fahren
    Connections {
        target: p.parent
        function onWidthChanged() { p.lively = false; calm.restart() }
        function onHeightChanged() { p.lively = false; calm.restart() }
    }

    // Wohin fiele die Platte, wenn man hier loslässt?
    function edgeAt(x, y) {
        const d = { left: x - leftEdge, right: parent.width - x, top: y, bottom: parent.height - y }
        return Object.keys(d).reduce((a, b) => d[b] < d[a] ? b : a)
    }
    property string target: place
    function drop(x, y) {
        const e = target, side = e === "left" || e === "right"
        // Quer zum alten Rand zählt die Hand, sonst die Mitte der Platte
        const c = side === upright ? (side ? drag.y + height / 2 : drag.x + width / 2 - leftEdge) : (side ? y : x - leftEdge)
        let f = clamp(c / (side ? parent.height : parent.width - leftEdge), 0, 1)
        if (Math.abs(f - 0.5) < 0.06) f = 0.5 // Mitte zieht an
        dragging = false
        app.setPart("bar", { position: e, at: f })
    }

    Rectangle { // Schatten der künftigen Lage
        parent: p.parent; z: p.z - 1
        readonly property bool side: p.target === "left" || p.target === "right"
        opacity: p.dragging ? 1 : 0; visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
        width: side ? 60 : Math.min(420, parent.width - 40); height: side ? Math.min(420, parent.height - 40) : 60; radius: Theme.radiusXl
        x: p.target === "left" ? p.leftEdge + p.gap : p.target === "right" ? parent.width - width - p.gap : (parent.width + p.leftEdge - width) / 2
        y: p.target === "top" ? p.gap : p.target === "bottom" ? parent.height - height - p.gap : (parent.height - height) / 2
        Behavior on x { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Behavior on y { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Behavior on width { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Behavior on height { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        color: Qt.alpha(Theme.colorGlowLagoon, 0.28); border.width: 2; border.color: Theme.colorAccent
    }
    Glass { canvas: p.canvas; radius: Theme.radiusXl }
    MouseArea { anchors.fill: parent; hoverEnabled: true; onWheel: (w) => w.accepted = true } // zwischen den Knöpfen passiert nichts

    ToolBar {
        id: tools
        app: p.app; canvas: p.canvas; upright: p.upright; z: 2
        x: !p.upright ? p.gripSize + 6 : p.place === "left" ? 4 : p.width - width - 4
        y: p.upright ? p.gripSize : p.place === "bottom" ? p.height - height - 4 : 4
        width: p.upright ? cell : p.width - 2 * (p.gripSize + 6); height: p.upright ? p.height - p.gripSize - 8 : cell
    }
    Item { // Griff
        x: !p.upright ? 2 : tools.x; y: p.upright ? 2 : tools.y
        width: p.upright ? tools.width : p.gripSize + 4; height: p.upright ? p.gripSize - 2 : tools.height
        Accessible.role: Accessible.Grip; Accessible.name: qsTr("Leiste verschieben")
        Grid {
            anchors.centerIn: parent; columns: p.upright ? 3 : 2; spacing: 4
            Repeater { model: 6; delegate: Rectangle { width: 4; height: 4; radius: 2; color: gm.pressed ? Theme.colorAccent : gm.containsMouse ? Theme.colorTextPrimary : Theme.colorTextTertiary } }
        }
        MouseArea {
            id: gm; anchors.fill: parent; anchors.margins: -2; hoverEnabled: true; preventStealing: true
            cursorShape: pressed ? Qt.ClosedHandCursor : Qt.OpenHandCursor
            property point from
            onPressed: (m) => { const q = mapToItem(p.parent, m.x, m.y); from = Qt.point(q.x - p.x, q.y - p.y); p.target = p.place }
            onPositionChanged: (m) => {
                if (!pressed) return
                const q = mapToItem(p.parent, m.x, m.y)
                p.drag = Qt.point(p.clamp(q.x - from.x, -p.width / 2, p.parent.width - 60), p.clamp(q.y - from.y, 0, p.parent.height - 40))
                if (!p.dragging) { if (Math.hypot(q.x - from.x - p.home.x, q.y - from.y - p.home.y) < 6) return; p.penbar.menu.visible = false; p.dragging = true }
                p.target = p.edgeAt(q.x, q.y)
            }
            onReleased: (m) => { if (!p.dragging) return; const q = mapToItem(p.parent, m.x, m.y); p.drop(q.x, q.y) }
            onCanceled: p.dragging = false
        }
    }
    Rectangle {
        color: Theme.colorDivider
        x: !p.upright ? 14 : p.place === "left" ? 52 : p.width - 53; y: p.upright ? 14 : p.place === "bottom" ? p.height - 53 : 52
        width: p.upright ? 1 : p.width - 28; height: p.upright ? p.height - 28 : 1
    }
    PenBar {
        id: penbar
        app: p.app; upright: p.upright; toRight: p.place === "left"; tight: p.parent.width - p.leftEdge < 890; below: p.place === "top"
        x: !p.upright ? 0 : p.place === "left" ? 53 : 4; y: p.upright ? 0 : p.place === "bottom" ? 3 : 54
        width: p.upright ? column : p.width; height: p.upright ? p.height : 46
    }
}
