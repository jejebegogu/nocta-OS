// Datum, Typ und Größe einer Zeile der Liste, unter den Spalten von ListHeader.qml (D-225)
import QtQuick
import Nocta.Design

Item {
    id: c
    required property var view
    required property var head           // ListHeader
    property string path
    property date changed
    property bool isDir: false
    property real bytes: 0
    property int rev: 0                  // zählt hoch, wenn etwas geöffnet wurde
    Connections { target: c.view; function onDatesChanged() { c.rev++ } }

    component Cell: Text {
        width: parent.width; anchors.verticalCenter: parent.verticalCenter; leftPadding: 8; rightPadding: 8
        elide: Text.ElideRight; textFormat: Text.PlainText; color: Theme.colorTextTertiary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
    }
    Item { x: c.head.nameX + c.head.nameW; width: c.head.dateW; height: parent.height
        Cell { text: c.rev, c.view.dateKey, !c.path ? "" : c.view.dateText(c.path, c.changed) } }
    Item { x: c.head.nameX + c.head.nameW + c.head.dateW; width: c.head.typeW; height: parent.height; visible: width > 0
        Cell { text: c.path ? fs.kindName(c.path) : "" } }
    Item { x: c.head.nameX + c.head.nameW + c.head.dateW + c.head.typeW; width: c.head.sizeW; height: parent.height; visible: width > 0
        Cell { horizontalAlignment: Text.AlignRight; text: c.isDir ? "" : fs.humanBytes(c.bytes) } }
}
