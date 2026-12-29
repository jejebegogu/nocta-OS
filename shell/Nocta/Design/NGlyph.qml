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
        case "bluetooth":
            c.moveTo(5, 5.5); c.lineTo(13, 12.5); c.lineTo(9, 16); c.lineTo(9, 2); c.lineTo(13, 5.5); c.lineTo(5, 12.5); c.stroke(); break;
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
        case "history": c.arc(9, 9, 6.5, Math.PI * 1.1, Math.PI * 0.9 + Math.PI * 2 - 0.001, false); c.stroke(); c.beginPath(); c.moveTo(2, 5.5); c.lineTo(2.6, 9); c.lineTo(5.9, 7.7); c.stroke(); c.beginPath(); c.moveTo(9, 5.5); c.lineTo(9, 9); c.lineTo(11.5, 10.5); c.stroke(); break;
        case "check": c.moveTo(4, 9.5); c.lineTo(7.5, 13); c.lineTo(14, 5.5); c.stroke(); break;
        case "lock": c.rect(4, 8.5, 10, 7); c.stroke(); c.beginPath(); c.moveTo(6.5, 8.5); c.lineTo(6.5, 6); c.arc(9, 6, 2.5, Math.PI, 0); c.lineTo(11.5, 8.5); c.stroke(); break;
        case "globe": c.arc(9, 9, 6.5, 0, Math.PI * 2); c.moveTo(2.5, 9); c.lineTo(15.5, 9); c.stroke(); c.beginPath(); c.ellipse(6, 2.5, 6, 13); c.stroke(); break;
        case "user": c.arc(9, 6.5, 3, 0, Math.PI * 2); c.stroke(); c.beginPath(); c.moveTo(3.5, 15.5); c.bezierCurveTo(3.5, 10.5, 14.5, 10.5, 14.5, 15.5); c.stroke(); break;
        case "back": c.moveTo(11, 4); c.lineTo(6, 9); c.lineTo(11, 14); c.stroke(); break;
        case "forward": c.moveTo(7, 4); c.lineTo(12, 9); c.lineTo(7, 14); c.stroke(); break;
        case "up": c.moveTo(4, 11); c.lineTo(9, 6); c.lineTo(14, 11); c.stroke(); break;
        case "search": c.arc(8, 8, 4.5, 0, Math.PI * 2); c.moveTo(11.5, 11.5); c.lineTo(15, 15); c.stroke(); break;
        case "home": c.moveTo(3, 9); c.lineTo(9, 3.5); c.lineTo(15, 9); c.moveTo(5, 8); c.lineTo(5, 15); c.lineTo(13, 15); c.lineTo(13, 8); c.stroke(); break;
        case "desktop": c.rect(2.5, 3.5, 13, 9); c.moveTo(7, 15.5); c.lineTo(11, 15.5); c.moveTo(9, 12.5); c.lineTo(9, 15.5); c.stroke(); break;
        case "doc": c.moveTo(4.5, 2.5); c.lineTo(10.5, 2.5); c.lineTo(13.5, 5.5); c.lineTo(13.5, 15.5); c.lineTo(4.5, 15.5); c.closePath();
            c.moveTo(7, 9); c.lineTo(11, 9); c.moveTo(7, 12); c.lineTo(11, 12); c.stroke(); break;
        case "download": c.moveTo(9, 2.5); c.lineTo(9, 11); c.moveTo(5, 7.5); c.lineTo(9, 11.5); c.lineTo(13, 7.5); c.moveTo(3, 15); c.lineTo(15, 15); c.stroke(); break;
        case "folder": c.moveTo(2.5, 14.5); c.lineTo(2.5, 3.5); c.lineTo(7, 3.5); c.lineTo(8.5, 5.5); c.lineTo(15.5, 5.5); c.lineTo(15.5, 14.5); c.closePath(); c.stroke(); break;
        case "image": c.rect(2.5, 3.5, 13, 11); c.moveTo(4, 13); c.lineTo(8, 8.5); c.lineTo(11, 11.5); c.lineTo(12.5, 10); c.lineTo(15, 12.5); c.stroke(); break;
        case "audio": c.moveTo(7, 13); c.lineTo(7, 3.5); c.lineTo(14, 2.5); c.lineTo(14, 11.5); c.stroke();
            c.beginPath(); c.arc(5.5, 13.5, 2, 0, Math.PI * 2); c.arc(12.5, 12, 2, 0, Math.PI * 2); c.fill(); break;
        case "video": c.rect(2.5, 4.5, 13, 9); c.stroke(); c.beginPath(); c.moveTo(7.5, 7); c.lineTo(11.5, 9); c.lineTo(7.5, 11); c.closePath(); c.fill(); break;
        case "trash": c.moveTo(3, 5); c.lineTo(15, 5); c.moveTo(7, 5); c.lineTo(7, 3); c.lineTo(11, 3); c.lineTo(11, 5);
            c.moveTo(4.5, 5); c.lineTo(5.5, 15.5); c.lineTo(12.5, 15.5); c.lineTo(13.5, 5); c.stroke(); break;
        case "drive": c.rect(2.5, 6.5, 13, 6); c.stroke(); c.beginPath(); c.arc(12.5, 9.5, 0.9, 0, Math.PI * 2); c.fill(); break;
        case "panel": c.rect(2.5, 2.5, 13, 13); c.moveTo(2.5, 6.5); c.lineTo(15.5, 6.5); c.stroke(); break;
        case "dock": c.rect(2.5, 2.5, 13, 13); c.stroke(); for (let i = 0; i < 3; i++) c.fillRect(4.6 + i * 3.3, 11.2, 2.2, 2.2); break;
        case "widgets": c.rect(2.5, 2.5, 5.5, 5.5); c.rect(10.5, 2.5, 5, 9); c.rect(2.5, 10.5, 5.5, 5); c.stroke(); break;
        case "more": // drei Punkte
            for (let i = 0; i < 3; i++) { c.beginPath(); c.arc(4 + i * 5, 9, 1.5, 0, Math.PI * 2); c.fill(); }
            break;
        case "pin": // Reißzwecke
            c.moveTo(6.5, 2.5); c.lineTo(11.5, 2.5); c.moveTo(7.5, 2.5); c.lineTo(7, 8); c.lineTo(4.5, 10.5); c.lineTo(13.5, 10.5);
            c.lineTo(11, 8); c.lineTo(10.5, 2.5); c.moveTo(9, 10.5); c.lineTo(9, 15.5); c.stroke(); break;
        case "grid": for (const x of [3, 10]) for (const y of [3, 10]) c.rect(x, y, 5, 5); c.stroke(); break;
        case "list": for (const y of [4.5, 9, 13.5]) { c.moveTo(3, y); c.lineTo(3.5, y); c.moveTo(6.5, y); c.lineTo(15, y); } c.stroke(); break;
        case "filter": c.moveTo(3, 5.5); c.lineTo(15, 5.5); c.moveTo(5.5, 9.5); c.lineTo(12.5, 9.5); c.moveTo(8, 13.5); c.lineTo(10, 13.5); c.stroke(); break;
        case "plus": c.moveTo(9, 4); c.lineTo(9, 14); c.moveTo(4, 9); c.lineTo(14, 9); c.stroke(); break;
        case "gear":
            c.arc(9, 9, 2.6, 0, Math.PI * 2); c.stroke(); c.beginPath();
            for (let i = 0; i < 6; i++) { const a = i * Math.PI / 3; c.moveTo(9 + Math.cos(a) * 4.8, 9 + Math.sin(a) * 4.8); c.lineTo(9 + Math.cos(a) * 7.2, 9 + Math.sin(a) * 7.2); }
            c.stroke(); c.beginPath(); c.arc(9, 9, 5, 0, Math.PI * 2); c.stroke(); break;
        case "palette": // Farbpalette mit Daumenloch und drei Klecksen
            c.moveTo(9, 2.5); c.bezierCurveTo(4.8, 2.5, 2, 5.4, 2, 9); c.bezierCurveTo(2, 12.8, 5, 15.5, 8.6, 15.5);
            c.bezierCurveTo(10.6, 15.5, 10.6, 14, 10, 13); c.bezierCurveTo(9.4, 11.8, 10.2, 10.8, 11.6, 10.8); c.lineTo(13.4, 10.8);
            c.bezierCurveTo(15.2, 10.8, 16, 9.8, 16, 8.4); c.bezierCurveTo(16, 5, 13, 2.5, 9, 2.5); c.closePath(); c.stroke();
            for (const d of [[5.4, 8.8], [7.4, 5.8], [11, 5.8]]) { c.beginPath(); c.arc(d[0], d[1], 1.05, 0, Math.PI * 2); c.fill(); } break;
        case "terminal":
            c.roundedRect(2, 3, 14, 12, 2, 2); c.stroke(); c.beginPath();
            c.moveTo(5, 7); c.lineTo(7.5, 9); c.lineTo(5, 11); c.moveTo(9.5, 11.5); c.lineTo(12.5, 11.5); c.stroke(); break;
        case "keyboard":
            c.roundedRect(2, 5, 14, 9, 2, 2); c.stroke(); c.beginPath();
            for (let i = 0; i < 4; i++) { c.moveTo(5 + i * 2.7, 8); c.lineTo(5.2 + i * 2.7, 8); }
            c.moveTo(6, 11); c.lineTo(12, 11); c.stroke(); break;
        case "shortcut": // zwei Tastenkappen (Tastenkürzel, getrennt von „keyboard“)
            c.roundedRect(2, 6, 6, 6, 1.5, 1.5); c.roundedRect(10, 6, 6, 6, 1.5, 1.5); c.stroke(); c.beginPath();
            c.moveTo(4.2, 10); c.lineTo(5.8, 10); c.moveTo(12, 8.2); c.lineTo(14, 8.2); c.stroke(); break;
        case "boot": // Startauswahl: Liste mit gewähltem Eintrag
            c.roundedRect(2.5, 3, 13, 12, 2, 2); c.stroke(); c.beginPath();
            c.moveTo(5.5, 6.8); c.lineTo(7, 7.8); c.lineTo(5.5, 8.8); c.moveTo(8.5, 7.8); c.lineTo(12.5, 7.8);
            c.moveTo(8.5, 11.5); c.lineTo(12.5, 11.5); c.stroke(); break;
        case "chip":
            c.rect(5, 5, 8, 8); c.stroke(); c.beginPath();
            for (let i = 0; i < 3; i++) { const p = 6.8 + i * 2.2; c.moveTo(p, 2.5); c.lineTo(p, 5); c.moveTo(p, 13); c.lineTo(p, 15.5); c.moveTo(2.5, p); c.lineTo(5, p); c.moveTo(13, p); c.lineTo(15.5, p); }
            c.stroke(); break;
        case "power": c.arc(9, 9.5, 6, -Math.PI * 0.3, Math.PI * 1.3); c.moveTo(9, 2.5); c.lineTo(9, 8.5); c.stroke(); break;
        case "info":
            c.arc(9, 9, 7, 0, Math.PI * 2); c.stroke(); c.beginPath(); c.moveTo(9, 8); c.lineTo(9, 12.5); c.stroke();
            c.beginPath(); c.arc(9, 5.5, 0.9, 0, Math.PI * 2); c.fill(); break;
        }
    }
}
