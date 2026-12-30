// Bild, das die obere Rundung einer Karte ausfüllt
import QtQuick
Item {
    id: r
    property string source
    readonly property int status: img.status
    Image { id: img; anchors.fill: parent; source: r.source; fillMode: Image.PreserveAspectCrop; asynchronous: true; visible: false; sourceSize.width: 720 }
    Canvas {
        anchors.fill: parent; visible: img.status === Image.Ready
        readonly property bool ok: img.status === Image.Ready
        onOkChanged: if (ok) loadImage(r.source)
        onImageLoaded: requestPaint()
        onWidthChanged: requestPaint()
        onPaint: {
            const c = getContext("2d"), w = width, h = height, q = 17; c.reset()
            if (!isImageLoaded(r.source)) return
            c.beginPath(); c.moveTo(0, h); c.lineTo(0, q); c.arcTo(0, 0, q, 0, q); c.lineTo(w - q, 0); c.arcTo(w, 0, w, q, q); c.lineTo(w, h); c.closePath(); c.clip()
            const iw = img.implicitWidth, ih = img.implicitHeight, s = Math.max(w / iw, h / ih)
            c.drawImage(r.source, (w - iw * s) / 2, (h - ih * s) / 2, iw * s, ih * s)
        }
    }
}
