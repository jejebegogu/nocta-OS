// Karte eines Eintrags: Knoten für Links, ziehbar auf Senses
import QtQuick
import Nocta.Design
import "Model.js" as M
Rectangle {
    id: c
    property string list
    property string key
    readonly property string path: list + ".#" + key
    readonly property var e: Doc.e(path)
    property bool idle
    property real pad: 7
    default property alias body: col.data
    property alias spacing: col.spacing
    implicitHeight: col.implicitHeight + 2 * pad; radius: 11
    color: "#12ffffff"
    border { width: idle ? 0 : 1; color: hh.hovered ? "#3dffffff" : "#1fffffff" }
    Behavior on border.color { ColorAnimation { duration: Theme.durationHover } }
    NumberAnimation on opacity { from: 0; to: 1; duration: Theme.durationNormal; running: !!Doc.page && !!Doc.page.ready }
    HoverHandler { id: hh }
    Loader { anchors.fill: parent; active: c.idle; sourceComponent: Dashes { radius: 11; color: "#3dffffff" } }
    MouseArea {
        property point from
        anchors.fill: parent; preventStealing: !!Doc.top && !!Doc.top.dragging; cursorShape: Doc.top && Doc.top.dragging ? Qt.ClosedHandCursor : Qt.ArrowCursor
        onPressed: e => { from = Qt.point(e.x, e.y); forceActiveFocus() }
        onPositionChanged: e => { if (Doc.top.dragging) Doc.top.dragMove(this, e); else if (Math.abs(e.y - from.y) + Math.abs(e.x - from.x) > 7) Doc.top.dragStart(c.path + ".name", this, e) }
        onReleased: if (Doc.top.dragging) Doc.top.dragEnd(true)
        onCanceled: Doc.top.dragEnd(false)
    }
    Column { id: col; x: c.pad; y: c.pad; width: c.width - 2 * c.pad; spacing: 7 }
    Node { node: c.key; field: false; radius: 11 }
}
