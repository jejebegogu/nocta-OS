// Strichprobe auf einem Fetzen Papier: echte Farbe, Dicke im Verhältnis
import QtQuick

Rectangle {
    id: c
    property string tool
    property color ink
    property real size: 0.5
    readonly property bool wide: tool === "highlighter"
    radius: height / 2; color: "#F2F5F4"; antialiasing: true
    Canvas {
        anchors.fill: parent
        readonly property string key: c.ink + c.tool + c.size + width
        onKeyChanged: requestPaint()
        onPaint: {
            const g = getContext("2d"), w = width, h = height, m = h * 0.5
            const thick = Math.max(1, Math.min(h * 0.62, c.size * (c.tool === "eraser" ? 1.1 : c.wide ? 1.7 : 4.2)))
            g.reset(); g.strokeStyle = c.ink; g.lineCap = "round"; g.lineWidth = thick; g.globalAlpha = c.wide ? 0.8 : 1
            const a = m * 0.9 + thick / 4, y = Math.max(0, (h - thick) / 2 - 2.5)
            g.beginPath(); g.moveTo(a, h / 2 + y * 0.8); g.bezierCurveTo(w * 0.4, h / 2 - y * 1.6, w * 0.6, h / 2 + y * 1.6, w - a, h / 2 - y * 0.8); g.stroke()
        }
    }
}
