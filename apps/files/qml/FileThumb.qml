// Symbol einer Datei, bei Bildern und Videos ihr Vorschaubild (D-225). Bis es da ist, und wenn es
// keins gibt, bleibt das gezeichnete Symbol stehen.
import QtQuick
import QtQuick.Window

Item {
    id: t
    property string path: ""
    property string kind: "other"
    property string ext: ""
    property date changed
    property size box: Qt.size(width, height) // Vorschaubilder dürfen größer sein als das Symbol
    readonly property bool ready: img.status === Image.Ready
    function toDataURL() { return ic.toDataURL() }
    FileIcon {
        id: ic; anchors.fill: parent; kind: t.kind; ext: t.ext
        opacity: t.ready ? 0 : 1 // nicht visible: Sonst fehlte beim Ziehen das Bild
    }
    Image {
        id: img
        readonly property real dpr: Screen.devicePixelRatio
        anchors.centerIn: parent; width: t.box.width; height: t.box.height; asynchronous: true
        source: fs.thumb(t.path, t.kind, t.changed)
        sourceSize: Qt.size(Math.ceil(t.box.width * dpr), Math.ceil(t.box.height * dpr))
        fillMode: Image.PreserveAspectFit; smooth: true
    }
}
