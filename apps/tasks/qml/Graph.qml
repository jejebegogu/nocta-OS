// Verlaufsgrafik 0..1: weiche Fläche im Akzent, Linie 1,5 px, dezente Hilfslinien.
import QtQuick
import Nocta.Design

Canvas {
    id: g
    property var values: []
    property color color: Theme.colorAccent
    onValuesChanged: requestPaint()
    onPaint: {
        const c = getContext("2d"); c.reset();
        const w = width, h = height, n = 60;
        c.strokeStyle = "rgba(255,255,255,0.06)"; c.lineWidth = 1;
        for (let i = 1; i < 4; i++) { c.beginPath(); c.moveTo(0, Math.round(h * i / 4) + 0.5); c.lineTo(w, Math.round(h * i / 4) + 0.5); c.stroke(); }
        if (values.length < 2) return;
        const pts = values.slice(-n);
        const step = w / (n - 1), x0 = w - (pts.length - 1) * step;
        const y = v => h - 2 - Math.max(0, Math.min(1, v)) * (h - 4);
        c.beginPath(); c.moveTo(x0, h);
        for (let i = 0; i < pts.length; i++) c.lineTo(x0 + i * step, y(pts[i]));
        c.lineTo(w, h); c.closePath();
        const gr = c.createLinearGradient(0, 0, 0, h);
        gr.addColorStop(0, Qt.rgba(g.color.r, g.color.g, g.color.b, 0.45)); gr.addColorStop(1, Qt.rgba(g.color.r, g.color.g, g.color.b, 0.02));
        c.fillStyle = gr; c.fill();
        c.beginPath();
        for (let i = 0; i < pts.length; i++) { const px = x0 + i * step; i ? c.lineTo(px, y(pts[i])) : c.moveTo(px, y(pts[i])) }
        c.strokeStyle = g.color; c.lineWidth = 1.5; c.lineJoin = "round"; c.stroke();
    }
}
