import QtQuick
Canvas {
    id: c
    property color color: "white"
    property real radius: 10
    onColorChanged: requestPaint()
    onWidthChanged: requestPaint()
    onHeightChanged: requestPaint()
    onPaint: {
        const g = getContext("2d"); g.reset()
        g.strokeStyle = c.color; g.lineWidth = 1; g.setLineDash([4, 3])
        g.beginPath(); g.roundedRect(0.5, 0.5, width - 1, height - 1, radius, radius); g.stroke()
    }
}
