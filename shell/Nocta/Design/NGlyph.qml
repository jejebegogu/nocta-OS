// Linien-Glyphen 1.5 px im Stil der Fensterknöpfe (gezeichnet, keine Bilddateien).
import QtQuick

Canvas {
    id: g
    property string name
    property color color: Theme.colorTextSecondary
    implicitWidth: 18; implicitHeight: 18
    onNameChanged: requestPaint()
    onColorChanged: requestPaint()
    onPaint: {
        const c = getContext("2d"); c.reset();
        const s = width / 18; c.scale(s, s);
        c.strokeStyle = g.color; c.fillStyle = g.color; c.lineWidth = 1.5; c.lineCap = "round"; c.lineJoin = "round";
        c.beginPath();
        switch (g.name) {
        case "wifi":
            c.arc(9, 14, 10, Math.PI * 1.25, Math.PI * 1.75); c.stroke(); c.beginPath();
            c.arc(9, 14, 6.5, Math.PI * 1.25, Math.PI * 1.75); c.stroke(); c.beginPath();
            c.arc(9, 14, 1.4, 0, Math.PI * 2); c.fill(); break;
        case "sound":
            c.moveTo(2.5, 7); c.lineTo(5.5, 7); c.lineTo(9.5, 3.5); c.lineTo(9.5, 14.5); c.lineTo(5.5, 11); c.lineTo(2.5, 11); c.closePath(); c.stroke();
            c.beginPath(); c.arc(10, 9, 3.5, -Math.PI / 3, Math.PI / 3); c.stroke();
            c.beginPath(); c.arc(10, 9, 6.5, -Math.PI / 3, Math.PI / 3); c.stroke(); break;
        case "display":
            c.arc(9, 9, 3.2, 0, Math.PI * 2); c.stroke();
            for (let i = 0; i < 8; i++) { const a = i * Math.PI / 4; c.moveTo(9 + Math.cos(a) * 5.5, 9 + Math.sin(a) * 5.5); c.lineTo(9 + Math.cos(a) * 7.5, 9 + Math.sin(a) * 7.5); }
            c.stroke(); break;
        case "bell":
            c.moveTo(4, 13); c.lineTo(4, 8); c.arc(9, 8, 5, Math.PI, 0); c.lineTo(14, 13); c.closePath(); c.stroke();
            c.beginPath(); c.moveTo(3, 13); c.lineTo(15, 13); c.stroke();
            c.beginPath(); c.moveTo(7.5, 15.5); c.lineTo(10.5, 15.5); c.stroke(); break;
        case "battery":
            c.rect(2.5, 5.5, 11.5, 7); c.stroke(); c.beginPath(); c.moveTo(15.5, 8); c.lineTo(15.5, 10); c.stroke();
            c.fillRect(4.5, 7.5, 5, 3); break;
        case "info":
            c.arc(9, 9, 7, 0, Math.PI * 2); c.stroke(); c.beginPath(); c.moveTo(9, 8); c.lineTo(9, 12.5); c.stroke();
            c.beginPath(); c.arc(9, 5.5, 0.9, 0, Math.PI * 2); c.fill(); break;
        }
    }
}
