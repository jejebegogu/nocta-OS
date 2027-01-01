// Symbole der Notizen-App: Linien 1,5 px im 24er Raster, gleiche Formensprache wie NGlyph
import QtQuick
import Nocta.Design

Canvas {
    id: g
    property string name
    property color color: Theme.colorTextSecondary
    property color tint: "transparent" // Farbe der Spitze bei Stiften
    implicitWidth: 22; implicitHeight: 22
    onNameChanged: requestPaint()
    onColorChanged: requestPaint()
    onTintChanged: requestPaint()
    onPaint: {
        const c = getContext("2d"); c.reset();
        const s = width / 24; c.scale(s, s);
        c.strokeStyle = g.color; c.fillStyle = g.color; c.lineWidth = 1.6; c.lineCap = "round"; c.lineJoin = "round";
        const line = (...p) => { c.beginPath(); c.moveTo(p[0], p[1]); for (let i = 2; i < p.length; i += 2) c.lineTo(p[i], p[i + 1]); c.stroke() }
        const shape = (...p) => { c.beginPath(); c.moveTo(p[0], p[1]); for (let i = 2; i < p.length; i += 2) c.lineTo(p[i], p[i + 1]); c.closePath() }
        const circle = (x, y, r) => { c.beginPath(); c.arc(x, y, r, 0, Math.PI * 2) }
        const tip = () => { if (g.tint.a > 0) { c.fillStyle = g.tint; c.fill(); c.fillStyle = g.color } }
        switch (g.name) {
        // Stifte stehen senkrecht, Spitze oben
        case "gel":
            shape(8, 22, 8, 10, 10.6, 5, 13.4, 5, 16, 10, 16, 22); c.stroke()
            shape(10.6, 5, 11.4, 1.8, 12.6, 1.8, 13.4, 5); tip(); c.stroke()
            line(8, 11, 16, 11); line(8, 14, 16, 14); line(8, 17, 16, 17); break
        case "fountain":
            shape(7.5, 22, 7.5, 16, 16.5, 16, 16.5, 22); c.stroke()
            c.beginPath(); c.moveTo(8, 16); c.bezierCurveTo(6.5, 10, 10.5, 5, 12, 1.8); c.bezierCurveTo(13.5, 5, 17.5, 10, 16, 16); c.closePath(); tip(); c.stroke()
            line(12, 3, 12, 9.5); circle(12, 10.8, 1.2); c.stroke(); break
        case "ballpoint":
            shape(9, 22, 9, 9, 11.2, 3.4, 12.8, 3.4, 15, 9, 15, 22); c.stroke()
            circle(12, 2.4, 1); tip(); c.stroke()
            line(9, 9, 15, 9); line(15, 13, 17.2, 13, 17.2, 19); break
        case "fineliner":
            shape(8, 22, 8, 12, 16, 12, 16, 22); c.stroke()
            shape(9.8, 12, 10.6, 6, 13.4, 6, 14.2, 12); c.stroke()
            shape(11.4, 6, 11.4, 2, 12.6, 2, 12.6, 6); tip(); c.stroke(); break
        case "highlighter":
            shape(6.5, 22, 6.5, 13, 17.5, 13, 17.5, 22); c.stroke()
            shape(8.5, 13, 9.5, 8, 14.5, 8, 15.5, 13); c.stroke()
            shape(9.5, 8, 9.5, 4.6, 14.5, 2, 14.5, 8); tip(); c.stroke(); break
        case "eraser":
            c.save(); c.translate(12, 11); c.rotate(-Math.PI / 4); c.beginPath(); c.roundedRect(-8, -4.6, 16, 9.2, 2, 2); c.stroke(); line(-1.5, -4.6, -1.5, 4.6); c.restore()
            line(9, 21, 20, 21); break
        case "lasso":
            c.beginPath(); c.ellipse(3, 3.5, 18, 12); c.stroke()
            c.beginPath(); c.moveTo(7, 14.5); c.bezierCurveTo(4, 17, 8.5, 18.5, 7, 21.5); c.stroke(); break
        case "lassorect":
            for (const [x, y, dx, dy] of [[4, 4, 1, 0], [10.5, 4, 1, 0], [17, 4, 1, 0], [4, 20, 1, 0], [10.5, 20, 1, 0], [17, 20, 1, 0], [4, 4, 0, 1], [4, 10.5, 0, 1], [4, 17, 0, 1], [20, 4, 0, 1], [20, 10.5, 0, 1], [20, 17, 0, 1]])
                line(x, y, x + dx * 3, y + dy * 3)
            break
        case "image": c.beginPath(); c.roundedRect(3, 4.5, 18, 15, 3, 3); c.stroke(); line(4, 17.5, 9.5, 11.5, 13.5, 15.5, 16, 13.2, 20.5, 17.5); circle(15.8, 9, 1.4); c.stroke(); break
        case "laser":
            circle(8, 16, 2.4); tip(); c.stroke(); line(11, 13, 20.5, 3.5)
            line(8, 9.5, 8, 11); line(1.8, 16, 3.2, 16); line(3.6, 11.6, 4.6, 12.6); line(8, 21, 8, 22.4); break
        case "hand":
            c.beginPath(); c.moveTo(7, 13); c.lineTo(7, 7.2); c.bezierCurveTo(7, 5.2, 9.6, 5.2, 9.6, 7.2); c.lineTo(9.6, 4.6); c.bezierCurveTo(9.6, 2.6, 12.3, 2.6, 12.3, 4.6)
            c.lineTo(12.3, 6); c.bezierCurveTo(12.3, 4.1, 15, 4.1, 15, 6); c.lineTo(15, 8.2); c.bezierCurveTo(15, 6.4, 17.6, 6.4, 17.6, 8.2); c.lineTo(17.6, 15)
            c.bezierCurveTo(17.6, 19.5, 15, 21.5, 12, 21.5); c.bezierCurveTo(8.5, 21.5, 7.5, 19, 4.4, 14.4); c.bezierCurveTo(3.6, 12.6, 5.6, 11.6, 7, 13); c.stroke(); break
        case "ruler":
            c.save(); c.translate(12, 12); c.rotate(-Math.PI / 4); c.beginPath(); c.roundedRect(-10.5, -4, 21, 8, 1.5, 1.5); c.stroke()
            for (let i = -3; i <= 3; i++) line(i * 2.6, -4, i * 2.6, i % 2 ? -1.8 : -0.4); c.restore(); break
        case "pipette": c.save(); c.translate(12, 12); c.rotate(Math.PI / 4)
            shape(-2.4, -3, 2.4, -3, 2.4, 7.4, 0, 11.4, -2.4, 7.4); tip(); c.stroke(); line(-4.6, -3, 4.6, -3)
            c.beginPath(); c.arc(0, -7.4, 3.1, Math.PI * 0.82, Math.PI * 2.18); c.lineTo(2.4, -3); c.lineTo(-2.4, -3); c.closePath(); c.fill(); c.stroke(); c.restore(); break
        case "geo": shape(2, 18, 22, 18, 12, 7); c.stroke(); c.beginPath(); c.arc(12, 18, 4.6, Math.PI, 0); c.stroke(); break
        case "text": line(4.5, 7, 4.5, 4.5, 19.5, 4.5, 19.5, 7); line(12, 4.5, 12, 19.5); line(9, 19.5, 15, 19.5); break
        case "note": shape(4, 3.5, 20, 3.5, 20, 14.5, 14.5, 20.5, 4, 20.5); if (g.tint.a > 0) { c.fillStyle = g.tint; c.fill() } c.stroke(); line(20, 14.5, 14.5, 14.5, 14.5, 20.5); line(7.5, 8, 16.5, 8); line(7.5, 11.5, 13, 11.5); break
        case "bold": c.lineWidth = 2.6; c.beginPath(); c.moveTo(7.5, 5); c.lineTo(13, 5); c.bezierCurveTo(18, 5, 18, 11.8, 13, 11.8); c.lineTo(7.5, 11.8); c.lineTo(13.5, 11.8); c.bezierCurveTo(19.4, 11.8, 19.4, 19, 13.5, 19); c.lineTo(7.5, 19); c.closePath(); c.stroke(); break
        case "italic": line(10, 5, 17.5, 5); line(6.5, 19, 14, 19); line(14, 5, 10, 19); break
        case "frame": c.beginPath(); c.roundedRect(3, 5, 18, 14, 2.5, 2.5); c.stroke(); line(7, 9.5, 7, 14.5); break
        case "onlines": line(3, 8, 21, 8); line(3, 19.5, 21, 19.5); c.lineWidth = 2; line(8.5, 18, 12, 10.5, 15.5, 18); line(9.8, 15.6, 14.2, 15.6); break
        case "undo": c.beginPath(); c.moveTo(8, 5); c.lineTo(4, 9); c.lineTo(8, 13); c.moveTo(4, 9); c.lineTo(14.5, 9); c.bezierCurveTo(21.5, 9, 21.5, 19, 14.5, 19); c.lineTo(9, 19); c.stroke(); break
        case "redo": c.beginPath(); c.moveTo(16, 5); c.lineTo(20, 9); c.lineTo(16, 13); c.moveTo(20, 9); c.lineTo(9.5, 9); c.bezierCurveTo(2.5, 9, 2.5, 19, 9.5, 19); c.lineTo(15, 19); c.stroke(); break
        case "pages": c.beginPath(); c.roundedRect(3, 4, 7, 7, 1.5, 1.5); c.roundedRect(3, 14, 7, 7, 1.5, 1.5); c.stroke(); line(14, 5.5, 21, 5.5); line(14, 9, 19, 9); line(14, 15.5, 21, 15.5); line(14, 19, 19, 19); break
        case "scroll": c.beginPath(); c.roundedRect(6, 1, 12, 8.4, 1.5, 1.5); c.roundedRect(6, 14.6, 12, 8.4, 1.5, 1.5); c.stroke(); line(3.5, 12, 20.5, 12); break
        case "beside": c.beginPath(); c.roundedRect(2.5, 4.5, 19, 15, 2.5, 2.5); c.stroke(); line(12, 4.5, 12, 19.5); break
        case "below": c.beginPath(); c.roundedRect(4.5, 2.5, 15, 19, 2.5, 2.5); c.stroke(); line(4.5, 12, 19.5, 12); break
        case "behind": c.beginPath(); c.roundedRect(3, 8, 14, 13.5, 2.5, 2.5); c.stroke(); line(7, 5, 7, 2.5, 21, 2.5, 21, 16.5, 19.5, 16.5); break
        case "swap": line(4, 8.5, 20, 8.5); line(16, 4.5, 20, 8.5, 16, 12.5); line(20, 16, 4, 16); line(8, 12.5, 4, 16, 8, 20); break
        case "flip": c.beginPath(); c.moveTo(12, 5.5); c.bezierCurveTo(9, 3, 5, 3.4, 2.5, 4.5); c.lineTo(2.5, 19); c.bezierCurveTo(5, 18, 9, 17.6, 12, 20); c.bezierCurveTo(15, 17.6, 19, 18, 21.5, 19); c.lineTo(21.5, 4.5); c.bezierCurveTo(19, 3.4, 15, 3, 12, 5.5); c.lineTo(12, 20); c.stroke(); break
        case "paper": shape(5, 2.5, 19, 2.5, 19, 21.5, 5, 21.5); c.stroke(); line(8, 8, 16, 8); line(8, 12, 16, 12); line(8, 16, 16, 16); break
        case "paperplus": c.beginPath(); c.moveTo(19, 11); c.lineTo(19, 2.5); c.lineTo(5, 2.5); c.lineTo(5, 21.5); c.lineTo(11, 21.5); c.stroke(); line(17, 15, 17, 22); line(13.5, 18.5, 20.5, 18.5); break
        case "export": line(12, 15, 12, 3); line(7.5, 7.2, 12, 2.8, 16.5, 7.2); line(5, 12, 5, 20.5, 19, 20.5, 19, 12); break
        case "wheel":
            circle(12, 12, 9.5); c.stroke(); circle(12, 12, 3.2); c.stroke()
            for (let i = 0; i < 6; i++) { const a = i * Math.PI / 3 + 0.5; line(12 + Math.cos(a) * 3.2, 12 + Math.sin(a) * 3.2, 12 + Math.cos(a) * 9.5, 12 + Math.sin(a) * 9.5) }
            break
        case "cards": c.save(); c.translate(12, 12); c.rotate(-0.16); c.beginPath(); c.roundedRect(-9, -6.5, 15, 11, 2, 2); c.stroke(); c.restore(); line(7, 20.5, 20, 20.5, 20, 9.5); break
        case "gear":
            circle(12, 12, 3.2); c.stroke(); circle(12, 12, 7); c.stroke()
            for (let i = 0; i < 8; i++) { const a = i * Math.PI / 4; line(12 + Math.cos(a) * 7, 12 + Math.sin(a) * 7, 12 + Math.cos(a) * 9.8, 12 + Math.sin(a) * 9.8) }
            break
        case "back": line(14.5, 5, 7.5, 12, 14.5, 19); break
        case "next": line(9.5, 5, 16.5, 12, 9.5, 19); break
        case "up": line(5, 14.5, 12, 7.5, 19, 14.5); break
        case "down": line(5, 9.5, 12, 16.5, 19, 9.5); break
        case "close": line(6, 6, 18, 18); line(18, 6, 6, 18); break
        case "check": line(4.5, 12.5, 9.8, 18, 19.5, 6.5); break
        case "minus": line(5, 12, 19, 12); break
        case "plus": line(12, 5, 12, 19); line(5, 12, 19, 12); break
        case "trash": line(4, 6.5, 20, 6.5); line(9, 6.5, 9, 3.5, 15, 3.5, 15, 6.5); line(6, 6.5, 7, 20.5, 17, 20.5, 18, 6.5); line(10, 10.5, 10.3, 17); line(14, 10.5, 13.7, 17); break
        case "copy": c.beginPath(); c.roundedRect(8, 8, 13, 13, 2.5, 2.5); c.stroke(); line(16, 4, 5.5, 4); line(4, 5.5, 4, 16); break
        case "duplicate": c.beginPath(); c.roundedRect(8, 8, 13, 13, 2.5, 2.5); c.stroke(); line(14.5, 11.5, 14.5, 17.5); line(11.5, 14.5, 17.5, 14.5); line(16, 4, 5.5, 4); line(4, 5.5, 4, 16); break
        case "paste": c.beginPath(); c.roundedRect(5, 4.5, 14, 17, 2.5, 2.5); c.stroke(); c.beginPath(); c.roundedRect(8.5, 2.5, 7, 4, 1.5, 1.5); c.stroke(); line(9, 12, 15, 12); line(9, 16, 13, 16); break
        case "cut": circle(6.5, 18, 2.8); c.stroke(); circle(17.5, 18, 2.8); c.stroke(); line(8, 15.6, 16.5, 3); line(16, 15.6, 7.5, 3); break
        case "crop": line(7, 2, 7, 17, 22, 17); line(2, 7, 17, 7, 17, 22); break
        case "rotate": c.beginPath(); c.arc(12, 12.5, 7.5, -Math.PI * 0.35, Math.PI * 1.35); c.stroke(); line(15.5, 1.8, 15.5, 5.9, 11.4, 6.4); break
        case "front": c.fillRect(8, 3, 13, 11); line(5, 10, 3, 10, 3, 21, 16, 21, 16, 17); break
        case "folder": shape(2.5, 19.5, 2.5, 4.5, 9, 4.5, 11.2, 7.5, 21.5, 7.5, 21.5, 19.5); c.stroke(); break
        case "folderplus": shape(2.5, 19.5, 2.5, 4.5, 9, 4.5, 11.2, 7.5, 21.5, 7.5, 21.5, 19.5); c.stroke(); line(12, 10.5, 12, 16.5); line(9, 13.5, 15, 13.5); break
        case "book": c.beginPath(); c.roundedRect(4.5, 2.5, 15, 19, 2.5, 2.5); c.stroke(); line(8.5, 2.5, 8.5, 21.5); break
        case "search": circle(10.5, 10.5, 6.3); c.stroke(); line(15.2, 15.2, 21, 21); break
        case "more": for (let i = 0; i < 3; i++) { circle(5 + i * 7, 12, 1.6); c.fill() } break
        case "magnet": c.beginPath(); c.moveTo(5, 4); c.lineTo(5, 12.5); c.arc(12, 12.5, 7, Math.PI, 0, true); c.lineTo(19, 4); c.lineTo(15, 4); c.lineTo(15, 12.5); c.arc(12, 12.5, 3, 0, Math.PI, false); c.lineTo(9, 4); c.closePath(); c.stroke(); line(5, 8, 9, 8); line(15, 8, 19, 8); break
        case "fit": line(4, 9, 4, 4, 9, 4); line(15, 4, 20, 4, 20, 9); line(20, 15, 20, 20, 15, 20); line(9, 20, 4, 20, 4, 15); break
        case "infinite": c.beginPath(); c.moveTo(12, 12); c.bezierCurveTo(8, 6, 2.5, 7, 2.5, 12); c.bezierCurveTo(2.5, 17, 8, 18, 12, 12); c.bezierCurveTo(16, 6, 21.5, 7, 21.5, 12); c.bezierCurveTo(21.5, 17, 16, 18, 12, 12); c.stroke(); break
        case "shuffle": c.beginPath(); c.moveTo(3, 7); c.bezierCurveTo(11, 7, 11, 17, 20, 17); c.moveTo(3, 17); c.bezierCurveTo(11, 17, 11, 7, 20, 7); c.stroke(); line(17.5, 4.2, 20.5, 7, 17.5, 9.8); line(17.5, 14.2, 20.5, 17, 17.5, 19.8); break
        case "stack": shape(12, 3, 21, 8, 12, 13, 3, 8); c.stroke(); line(3, 12, 12, 17, 21, 12); line(3, 16, 12, 21, 21, 16); break
        }
    }
}
