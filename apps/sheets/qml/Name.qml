// Kopfzeile eines Eintrags: Name links, rechts was dazukommt
import QtQuick
Row {
    id: r
    property string path
    property alias field: f
    property string placeholder
    property bool foldable: true
    property bool open
    default property alias tail: tail.data
    spacing: 2
    Icon { visible: r.foldable; name: r.open ? "down" : "right"; size: 22; tip: r.open ? "Collapse" : "Expand"; anchors.verticalCenter: parent.verticalCenter; onHit: Doc.fold(r.path) }
    Field { id: f; width: r.width - tail.width - 4 - (r.foldable ? 24 : 0); path: r.path + ".name"; placeholder: r.placeholder; bold: true; noNode: true; dragName: true; anchors.verticalCenter: parent.verticalCenter }
    Row { id: tail; spacing: 2; anchors.verticalCenter: parent.verticalCenter }
}
