// Waffenrad: Lieblingsstifte im Kreis, in der Mitte ein × zum Schließen. Öffnet sich an der
// Stiftspitze. Taste halten, hinfahren, loslassen wählt; kurz drücken lässt es offen zum Antippen.
import QtQuick
import Nocta.Design

Item {
    id: w
    property var app
    property var canvas
    property bool assigning: false // Antippen legt den jetzigen Stift ab
    property int hot: -1           // -1 nichts, -2 Mitte
    property real cx: width / 2
    property real cy: height / 2
    property real openedAt: 0
    property point from            // hier ging es auf; am Rand liegt die Mitte daneben
    property bool moved: false
    readonly property var slots: app.cfg.wheel
    readonly property int count: slots.length
    readonly property real outer: Math.min(186, (Math.min(width, height) - 28) / 2)
    readonly property real inner: outer / 3
    signal picked(var slot)
    anchors.fill: parent
    visible: false

    function open(x, y, assign) {
        const m = outer + (outer < 186 ? 10 : 26)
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
    Rectangle { anchors.fill: parent; color: Qt.rgba(0.04, 0.09, 0.11, 0.16) }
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
        Item { // ein Ring aus einem Stück Glas
            anchors.centerIn: parent; width: 2 * w.outer; height: width
            Glass { canvas: w.canvas; shape: "ring"; inner: w.inner; count: w.count; at: Qt.point(w.cx, w.cy) }
        }
        Item { // Markierung aus leuchtendem Glas gleitet auf dem kürzesten Weg
            id: mark
            anchors.centerIn: parent; width: 2 * w.outer - 8; height: width
            property real turned: 0
            readonly property int hot: w.hot
            onHotChanged: {
                if (hot < 0) return
                const goal = hot * 360 / w.count, d = ((goal - turned) % 360 + 540) % 360 - 180
                if (opacity < 0.1) { glide.enabled = false; turned = goal; glide.enabled = true } else turned += d
            }
            rotation: turned
            Behavior on turned { id: glide; NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            opacity: w.hot >= 0 ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
            Glass { shape: "wedge"; inner: w.inner + 4; count: w.count }
        }
        Repeater {
            model: w.count
            delegate: Item {
                id: slot
                required property int index
                readonly property var s: w.slots[index]
                readonly property bool hot: w.hot === index
                readonly property real a: -Math.PI / 2 + index * 2 * Math.PI / w.count
                property real r: 126 + (hot ? 4 : 0)
                Behavior on r { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                x: ring.width / 2 + Math.cos(a) * r - 32; y: ring.height / 2 + Math.sin(a) * r - 32
                width: 64; height: 64
                scale: hot ? 1.14 : 1
                Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                Icon { anchors.horizontalCenter: parent.horizontalCenter; y: slot.s && slot.s.color ? 0 : 12; width: 30; height: 30; name: slot.s ? slot.s.tool : "plus"; color: slot.hot ? "#062B26" : Theme.colorTextPrimary; tint: slot.s && slot.s.color ? slot.s.color : "transparent"
                    Behavior on color { ColorAnimation { duration: Theme.durationHover } } }
                InkChip { visible: !!(slot.s && slot.s.color); anchors.horizontalCenter: parent.horizontalCenter; y: 33; width: 40; height: 16; tool: slot.s ? slot.s.tool : ""; ink: slot.s && slot.s.color ? slot.s.color : "#000000"; size: slot.s && slot.s.width ? slot.s.width : 0.5 }
                Label {
                    anchors.horizontalCenter: parent.horizontalCenter; y: 51; font.pixelSize: Theme.fontSizeCaption
                    color: slot.hot ? "#062B26" : Theme.colorTextSecondary; font.weight: slot.hot ? Font.DemiBold : Font.Normal
                    text: slot.s && slot.s.width ? Number(slot.s.width).toLocaleString(Qt.locale(), "f", slot.s.width * 10 % 1 > 0.01 && slot.s.width * 10 % 1 < 0.99 ? 2 : 1) + " mm" : ""
                }
            }
        }
        Item { // Glasperle in der Mitte
            anchors.centerIn: parent; width: 2 * w.inner - 20; height: width
            scale: w.hot === -2 ? 1.08 : 1
            Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
            Glass { canvas: w.canvas; radius: 200; at: Qt.point(w.cx, w.cy) }
            Rectangle { anchors.fill: parent; radius: width / 2; opacity: w.hot === -2 ? 0.92 : 0; border.width: 1; border.color: Qt.rgba(1, 1, 1, 0.6)
                Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
                gradient: Gradient { GradientStop { position: 0; color: Qt.lighter(Theme.colorDanger, 1.12) } GradientStop { position: 1; color: Theme.colorGlowCoral } } }
            Icon { anchors.centerIn: parent; width: 34; height: 34; name: "close"; color: w.hot === -2 ? Theme.colorTextOnDanger : Theme.colorTextPrimary }
            Accessible.role: Accessible.Button; Accessible.name: qsTr("Schließen")
        }
    }
    Item {
        anchors.horizontalCenter: ring.horizontalCenter
        y: w.cy - w.outer - 58 > 4 ? w.cy - w.outer - 58 : w.cy + w.outer + 26
        width: name.implicitWidth + 28; height: 32; visible: name.text !== ""
        Glass { canvas: w.canvas; radius: 16 }
        Label { id: name; anchors.centerIn: parent; text: w.assigning ? qsTr("Platz antippen, der Stift kommt dorthin") : w.hot >= 0 ? (w.slots[w.hot] ? w.app.toolName(w.slots[w.hot].tool) : qsTr("Leerer Platz")) : "" }
    }
}
