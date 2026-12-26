// Waffenrad: Lieblingsstifte im Kreis, in der Mitte ein × zum Schließen. Öffnet sich an der
// Stiftspitze. Taste halten, hinfahren, loslassen wählt; kurz drücken lässt es offen zum Antippen.
import QtQuick
import Nocta.Design

Item {
    id: w
    property var app
    property bool assigning: false // Antippen legt den jetzigen Stift ab
    property int hot: -1           // -1 nichts, -2 Mitte
    property real cx: width / 2
    property real cy: height / 2
    property real openedAt: 0
    property point from            // hier ging es auf; am Rand liegt die Mitte daneben
    property bool moved: false
    readonly property var slots: app.cfg.wheel
    readonly property int count: slots.length
    readonly property real outer: 178
    readonly property real inner: 58
    signal picked(var slot)
    anchors.fill: parent
    visible: false

    function open(x, y, assign) {
        const m = outer + 26
        cx = Math.max(m, Math.min(width - m, x)); cy = Math.max(m, Math.min(height - m, y))
        assigning = !!assign; hot = -1; openedAt = Date.now(); from = Qt.point(x, y); moved = false; visible = true; show.restart()
    }
    function close() { visible = false; hot = -1 }
    function at(x, y) {
        const dx = x - cx, dy = y - cy, r = Math.hypot(dx, dy)
        if (r < inner - 8) return -2
        if (r > outer + 60) return -1
        const step = 2 * Math.PI / count
        return Math.floor(((Math.atan2(dy, dx) + Math.PI / 2 + step / 2) / (2 * Math.PI) + 1) % 1 * count) % count
    }
    function hover(x, y) { if (Math.hypot(x - from.x, y - from.y) > 20) moved = true; hot = moved ? at(x, y) : -1 }
    function tap(x, y) {
        const i = at(x, y)
        if (i < 0) return close()
        choose(i)
    }
    function choose(i) {
        if (assigning) { app.setSlot(i, app.currentSlot()); assigning = false; hot = i; return }
        const s = slots[i]
        close()
        if (s) picked(s)
    }
    // Stifttaste losgelassen: nach einer Bewegung zählt das als Wahl
    function released(x, y) {
        const i = at(x, y)
        // Kurz gedrückt: Rad bleibt offen und wartet auf den Tipp
        if (!visible || !moved || Date.now() - openedAt < 220) return
        if (i >= 0) choose(i); else if (i === -2) close()
    }

    ParallelAnimation {
        id: show
        NumberAnimation { target: ring; property: "scale"; from: 0.6; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        NumberAnimation { target: w; property: "opacity"; from: 0; to: 1; duration: Theme.durationHover }
        NumberAnimation { target: ring; property: "rotation"; from: -14; to: 0; duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
    }
    Rectangle { anchors.fill: parent; color: Qt.rgba(0, 0, 0, 0.22) }
    MouseArea {
        id: area
        anchors.fill: parent; hoverEnabled: true
        onPositionChanged: (m) => w.hover(m.x, m.y)
        onPressed: (m) => w.hover(m.x, m.y)
        onClicked: (m) => w.tap(m.x, m.y)
        onWheel: (e) => { e.accepted = true; if (w.count) w.hot = ((w.hot < 0 ? 0 : w.hot + (e.angleDelta.y < 0 ? 1 : -1)) + w.count) % w.count }
    }
    Item {
        id: ring
        x: w.cx - width / 2; y: w.cy - height / 2
        width: 2 * w.outer + 40; height: width
        Canvas {
            id: paint
            anchors.fill: parent
            readonly property string key: w.count + ":" + w.hot + ":" + w.assigning
            onKeyChanged: requestPaint()
            onPaint: {
                const c = getContext("2d"); c.reset(); c.translate(width / 2, height / 2)
                const n = w.count, step = 2 * Math.PI / n, gap = 0.022
                for (let i = 0; i < n; i++) {
                    const hot = i === w.hot, a = -Math.PI / 2 + (i - 0.5) * step + gap, b = a + step - 2 * gap
                    const out = w.outer + (hot ? 14 : 0)
                    c.beginPath(); c.arc(0, 0, out, a, b); c.arc(0, 0, w.inner, b - 0.02, a + 0.02, true); c.closePath()
                    const g = c.createRadialGradient(0, 0, w.inner, 0, 0, out)
                    if (hot) { g.addColorStop(0, "rgba(42,157,143,0.94)"); g.addColorStop(1, "rgba(94,232,210,0.94)") }
                    else { g.addColorStop(0, "rgba(30,43,53,0.95)"); g.addColorStop(1, "rgba(46,64,77,0.95)") }
                    c.fillStyle = g; c.fill()
                    c.lineWidth = 1; c.strokeStyle = hot ? "rgba(255,255,255,0.75)" : "rgba(255,255,255,0.2)"; c.stroke()
                }
            }
        }
        Repeater {
            model: w.count
            delegate: Item {
                id: slot
                required property int index
                readonly property var s: w.slots[index]
                readonly property bool hot: w.hot === index
                readonly property real a: -Math.PI / 2 + index * 2 * Math.PI / w.count
                property real r: 122 + (hot ? 7 : 0)
                Behavior on r { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                x: ring.width / 2 + Math.cos(a) * r - 32; y: ring.height / 2 + Math.sin(a) * r - 32
                width: 64; height: 64
                scale: hot ? 1.14 : 1
                Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                Icon { anchors.horizontalCenter: parent.horizontalCenter; y: 2; width: 30; height: 30; name: slot.s ? slot.s.tool : "plus"; color: slot.hot ? "#062B26" : Theme.colorTextPrimary; tint: slot.s && slot.s.color ? slot.s.color : "transparent" }
                Rectangle { // Probe in echter Farbe und Dicke
                    visible: !!(slot.s && slot.s.color)
                    anchors.horizontalCenter: parent.horizontalCenter; y: 41 - height / 2
                    width: 34; height: slot.s ? Math.max(3, Math.min(11, slot.s.width * (slot.s.tool === "highlighter" ? 1.8 : 5))) : 0; radius: height / 2
                    color: slot.s && slot.s.color ? slot.s.color : "transparent"; border.width: 1; border.color: Qt.rgba(1, 1, 1, 0.35)
                }
                Label {
                    anchors.horizontalCenter: parent.horizontalCenter; y: 49; font.pixelSize: Theme.fontSizeCaption
                    color: slot.hot ? "#062B26" : Theme.colorTextSecondary
                    text: slot.s && slot.s.width ? Number(slot.s.width).toLocaleString(Qt.locale(), "f", slot.s.width * 10 % 1 > 0.01 && slot.s.width * 10 % 1 < 0.99 ? 2 : 1) + " mm" : ""
                }
            }
        }
        Rectangle {
            anchors.centerIn: parent; width: 2 * w.inner - 16; height: width; radius: width / 2
            color: w.hot === -2 ? Theme.colorDanger : "#F217222A"; border.width: 1; border.color: Theme.colorEdgeLight
            scale: w.hot === -2 ? 1.06 : 1
            Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
            Behavior on color { ColorAnimation { duration: Theme.durationHover } }
            Icon { anchors.centerIn: parent; width: 34; height: 34; name: "close"; color: w.hot === -2 ? Theme.colorTextOnDanger : Theme.colorTextPrimary }
            Accessible.role: Accessible.Button; Accessible.name: qsTr("Schließen")
        }
    }
    Rectangle {
        anchors.horizontalCenter: ring.horizontalCenter
        y: w.cy - w.outer - 58 > 4 ? w.cy - w.outer - 58 : w.cy + w.outer + 26
        width: name.implicitWidth + 28; height: 32; radius: 16; color: "#F21E2B35"; border.width: 1; border.color: Theme.colorEdgeLightSoft
        visible: name.text !== ""
        Label { id: name; anchors.centerIn: parent; text: w.assigning ? qsTr("Platz antippen, der Stift kommt dorthin") : w.hot >= 0 ? (w.slots[w.hot] ? w.app.toolName(w.slots[w.hot].tool) : qsTr("Leerer Platz")) : "" }
    }
}
