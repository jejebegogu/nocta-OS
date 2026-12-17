// Datei-Icon im Nocta-Stil: Ordner als Glasmappe in Lagune, Dateien als Blatt mit Eselsohr,
// Farbband je Art und Endung als Etikett. Gezeichnet, keine Bilddateien.
import QtQuick
import Nocta.Design

Canvas {
    id: ic
    property string kind: "other"
    property string ext: ""
    implicitWidth: 56; implicitHeight: 56
    onKindChanged: requestPaint()
    onExtChanged: requestPaint()
    readonly property var tint: ({
        folder: "#5EE8D2", image: "#C4644D", audio: "#B8963A", video: "#E07A93", text: "#BCCDD0",
        code: "#8CCBF2", pdf: "#FF9A80", archive: "#FFD866", exec: "#5EE8D2", other: "#8FA4A9"
    })
    function rr(c, x, y, w, h, r) {
        c.beginPath(); c.moveTo(x + r, y); c.lineTo(x + w - r, y); c.arcTo(x + w, y, x + w, y + r, r);
        c.lineTo(x + w, y + h - r); c.arcTo(x + w, y + h, x + w - r, y + h, r); c.lineTo(x + r, y + h);
        c.arcTo(x, y + h, x, y + h - r, r); c.lineTo(x, y + r); c.arcTo(x, y, x + r, y, r); c.closePath();
    }
    onPaint: {
        const c = getContext("2d"); c.reset();
        const s = width / 56; c.scale(s, s);
        const t = tint[kind] || tint.other;
        if (kind === "folder") {
            // Rückwand mit Reiter
            c.beginPath(); c.moveTo(6, 14); c.arcTo(6, 9, 11, 9, 4); c.lineTo(21, 9); c.lineTo(25, 13); c.lineTo(46, 13);
            c.arcTo(50, 13, 50, 17, 4); c.lineTo(50, 42); c.lineTo(6, 42); c.closePath();
            c.fillStyle = "#2A9D8F"; c.fill();
            // Vorderseite: Glas mit Verlauf und Lichtkante
            rr(c, 4, 18, 48, 30, 5);
            const g = c.createLinearGradient(0, 18, 0, 48); g.addColorStop(0, "#7AF0DC"); g.addColorStop(1, "#2FB5A3");
            c.fillStyle = g; c.fill();
            c.strokeStyle = "rgba(255,255,255,0.55)"; c.lineWidth = 1; rr(c, 4.5, 18.5, 47, 29, 4.5); c.stroke();
            c.fillStyle = "rgba(0,0,0,0.12)"; c.fillRect(8, 43, 40, 1.5);
            return;
        }
        // Blatt mit Eselsohr
        c.beginPath(); c.moveTo(13, 4); c.lineTo(35, 4); c.lineTo(45, 14); c.lineTo(45, 49);
        c.arcTo(45, 52, 42, 52, 3); c.lineTo(14, 52); c.arcTo(11, 52, 11, 49, 3); c.lineTo(11, 7); c.arcTo(11, 4, 14, 4, 3); c.closePath();
        const g = c.createLinearGradient(0, 4, 0, 52); g.addColorStop(0, "#3A4E5C"); g.addColorStop(1, "#1E2B35");
        c.fillStyle = g; c.fill();
        c.strokeStyle = "rgba(255,255,255,0.35)"; c.lineWidth = 1; c.stroke();
        c.beginPath(); c.moveTo(35, 4); c.lineTo(35, 12); c.arcTo(35, 14, 37, 14, 2); c.lineTo(45, 14); c.closePath();
        c.fillStyle = "rgba(255,255,255,0.28)"; c.fill();
        // Farbband und Etikett
        c.fillStyle = t; rr(c, 11, 34, 34, 12, 0); c.globalAlpha = 0.9; c.fill(); c.globalAlpha = 1;
        if (ext) {
            c.fillStyle = "#062B26"; c.font = "bold 8px 'Inter'"; c.textAlign = "center"; c.textBaseline = "middle";
            c.fillText(ext.split(".").pop().toUpperCase().slice(0, 4), 28, 40.5);
        }
        // kleines Motiv oben
        c.strokeStyle = t; c.fillStyle = t; c.lineWidth = 1.6; c.lineCap = "round"; c.lineJoin = "round";
        c.beginPath();
        switch (kind) {
        case "image": c.moveTo(16, 28); c.lineTo(22, 21); c.lineTo(26, 25); c.lineTo(30, 20); c.lineTo(38, 28); c.stroke();
            c.beginPath(); c.arc(20, 15, 2, 0, Math.PI * 2); c.fill(); break;
        case "audio": c.moveTo(24, 26); c.lineTo(24, 13); c.lineTo(33, 11); c.lineTo(33, 24); c.stroke();
            c.beginPath(); c.arc(22, 26, 2.5, 0, Math.PI * 2); c.arc(31, 24, 2.5, 0, Math.PI * 2); c.fill(); break;
        case "video": c.moveTo(23, 13); c.lineTo(33, 19.5); c.lineTo(23, 26); c.closePath(); c.fill(); break;
        case "code": c.moveTo(22, 14); c.lineTo(17, 19.5); c.lineTo(22, 25); c.moveTo(32, 14); c.lineTo(37, 19.5); c.lineTo(32, 25); c.stroke(); break;
        case "archive": for (let y = 9; y < 30; y += 4) { c.moveTo(27, y); c.lineTo(29, y); } c.stroke(); break;
        case "exec": c.moveTo(18, 15); c.lineTo(23, 19.5); c.lineTo(18, 24); c.moveTo(26, 24); c.lineTo(34, 24); c.stroke(); break;
        default: for (let y = 13; y < 30; y += 5) { c.moveTo(17, y); c.lineTo(y > 25 ? 30 : 38, y); } c.stroke();
        }
    }
}
