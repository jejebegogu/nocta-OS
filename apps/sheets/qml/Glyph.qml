// Gezeichnete Symbole im 16er-Raster
import QtQuick
Canvas {
    id: g
    property string name
    property color color: "white"
    implicitWidth: 16; implicitHeight: 16
    onNameChanged: requestPaint()
    onColorChanged: requestPaint()
    onWidthChanged: requestPaint()
    onPaint: {
        const c = getContext("2d"); c.reset(); c.scale(width / 16, height / 16)
        c.strokeStyle = g.color; c.fillStyle = g.color; c.lineWidth = 1.4; c.lineCap = "round"; c.lineJoin = "round"; c.beginPath()
        const l = (...p) => { c.moveTo(p[0], p[1]); for (let i = 2; i < p.length; i += 2) c.lineTo(p[i], p[i + 1]) }
        switch (g.name) {
        case "x": l(4, 4, 12, 12); l(12, 4, 4, 12); c.stroke(); break
        case "down": l(3.5, 6, 12.5, 6, 8, 11.5); c.closePath(); c.fill(); break
        case "right": l(6, 3.5, 11.5, 8, 6, 12.5); c.closePath(); c.fill(); break
        case "up": l(8, 13, 8, 3.5); l(4, 7.3, 8, 3.3, 12, 7.3); c.stroke(); break
        case "link": c.ellipse(1, 5, 7, 6); c.ellipse(8, 5, 7, 6); c.stroke(); break
        case "pen": l(3, 13, 3.6, 10.2, 10.8, 3, 13, 5.2, 5.8, 12.4, 3, 13); l(9.3, 4.6, 11.4, 6.7); c.stroke(); break
        case "half": c.arc(8, 8, 5.6, 0, Math.PI * 2); c.stroke(); c.beginPath(); c.arc(8, 8, 5.6, -Math.PI / 2, Math.PI / 2); c.closePath(); c.fill(); break
        case "web": c.arc(8, 8, 6, 0, Math.PI * 2); c.moveTo(2, 8); c.lineTo(14, 8); c.stroke(); c.beginPath(); c.ellipse(5.2, 2, 5.6, 12); c.stroke(); break
        case "prev": l(3.5, 10, 8, 5.5, 12.5, 10); c.stroke(); break
        case "next": l(3.5, 6, 8, 10.5, 12.5, 6); c.stroke(); break
        case "find": c.arc(7, 7, 4.2, 0, Math.PI * 2); c.stroke(); c.beginPath(); l(10.2, 10.2, 13.5, 13.5); c.stroke(); break
        case "undo": l(5.5, 2.8, 2.8, 5.5, 5.5, 8.2); c.moveTo(3, 5.5); c.lineTo(9.5, 5.5); c.arc(9.5, 9.3, 3.8, -Math.PI / 2, Math.PI / 2); c.lineTo(6, 13.1); c.stroke(); break
        case "redo": l(10.5, 2.8, 13.2, 5.5, 10.5, 8.2); c.moveTo(13, 5.5); c.lineTo(6.5, 5.5); c.arc(6.5, 9.3, 3.8, -Math.PI / 2, Math.PI / 2, true); c.lineTo(10, 13.1); c.stroke(); break
        case "reset": c.arc(8, 8.5, 5, -Math.PI * 0.9, Math.PI * 0.75); c.stroke(); c.beginPath(); l(2.4, 3.4, 3.2, 7, 6.8, 6.2); c.stroke(); break
        case "minus": l(4, 8, 12, 8); c.stroke(); break
        case "plus": l(4, 8, 12, 8); l(8, 4, 8, 12); c.stroke(); break
        case "image": c.rect(2, 3, 12, 10); l(3, 11.5, 6.5, 7.5, 9, 10, 10.5, 8.8, 13, 11.2); c.stroke(); break
        case "save": l(8, 2.5, 8, 9.5); l(4.8, 6.5, 8, 9.7, 11.2, 6.5); l(3, 13, 13, 13); c.stroke(); break
        case "turn": c.arc(8, 8, 5.4, Math.PI * 0.95, Math.PI * 1.8); c.stroke(); c.beginPath(); c.arc(8, 8, 5.4, -Math.PI * 0.05, Math.PI * 0.8); c.stroke(); c.beginPath(); l(12.9, 1.8, 12.7, 5, 9.6, 5); l(3.1, 14.2, 3.3, 11, 6.4, 11); c.stroke(); break
        case "check": l(3.5, 8.5, 6.6, 11.6, 12.5, 4.8); c.stroke(); break
        }
    }
}
