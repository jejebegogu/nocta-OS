import QtQuick
import Nocta.Design
import Nocta.Sheets
Item {
    id: p
    property color tint: "#f01c2b35"
    property color edge: "transparent"
    default property alias body: row.data
    property alias spacing: row.spacing
    property real leftPad: 13
    implicitWidth: row.implicitWidth + leftPad + 7; implicitHeight: 40
    GlassCard { x: -pad; y: -pad; width: p.width + 2 * pad; height: p.height + 2 * pad; radius: p.height / 2; tint: p.tint }
    Rectangle { anchors.fill: parent; radius: height / 2; color: "transparent"; border { width: p.edge.a > 0 ? 1 : 0; color: p.edge } }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
    Row { id: row; x: p.leftPad; height: parent.height; spacing: 7 }
}
