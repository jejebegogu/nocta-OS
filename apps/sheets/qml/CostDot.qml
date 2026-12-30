// Action grün, Bonus action orange, Reaction lila Stern
import QtQuick
Item {
    id: d
    property string kind
    property real size: kind === "r" ? 11 : 8
    property bool full: true
    property bool ring: false
    readonly property color tone: tones[kind] || "#4fd37c"
    readonly property var tones: ({ a: "#4fd37c", b: "#ff9d3f", r: "#b983ff" })
    implicitWidth: size; implicitHeight: size
    Rectangle { visible: d.kind !== "r"; anchors.fill: parent; radius: width / 2; color: d.full ? d.tone : "transparent"; border { width: d.ring ? 2 : 0; color: d.tone } Behavior on color { ColorAnimation { duration: 220 } } }
    Canvas {
        visible: d.kind === "r"; anchors.fill: parent
        readonly property bool full: d.full
        onFullChanged: requestPaint()
        onVisibleChanged: requestPaint()
        onWidthChanged: requestPaint()
        onPaint: {
            const c = getContext("2d"), r = width / 2; c.reset(); c.beginPath()
            for (let i = 0; i < 10; i++) { const a = -Math.PI / 2 + i * Math.PI / 5, q = (i % 2 ? 0.44 : 0.94) * r; c.lineTo(r + Math.cos(a) * q, r * 1.04 + Math.sin(a) * q) }
            c.closePath(); c.lineJoin = "round"; c.strokeStyle = d.tone; c.fillStyle = d.tone; c.lineWidth = r * 0.2
            if (full) c.fill()
            c.stroke()
        }
    }
}
