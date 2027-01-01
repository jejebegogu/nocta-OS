// Auswahl aus wenigen: rows [{k, n?, g?, tip?}]
import QtQuick
import Nocta.Design
Rectangle {
    id: s
    property var rows: []
    property var value
    property real cell: 0             // feste Breite je Feld
    signal pick(var k)
    implicitWidth: r.width + 6; implicitHeight: 32; radius: 16; color: "#38000000"
    Row { id: r; x: 3; y: 3
        Repeater { model: s.rows
            Rectangle { id: seg
                required property var modelData
                readonly property bool on: s.value === modelData.k
                width: s.cell || c.width + 20; height: s.height - 6; radius: height / 2
                color: on ? Qt.alpha(Theme.colorAccent, 0.25) : m.containsMouse ? "#14ffffff" : "transparent"
                Behavior on color { ColorAnimation { duration: Theme.durationFast } }
                Row { id: c; anchors.centerIn: parent; spacing: 5
                    Glyph { visible: !!seg.modelData.g; name: seg.modelData.g || ""; anchors.verticalCenter: parent.verticalCenter; color: seg.on ? Theme.colorAccent : Theme.colorTextSecondary }
                    Txt { visible: !!seg.modelData.n; text: seg.modelData.n || ""; font { pixelSize: 12; weight: Font.Medium } color: seg.on ? Theme.colorAccent : Theme.colorTextSecondary } }
                Accessible.role: Accessible.RadioButton; Accessible.name: modelData.n || modelData.tip || ""
                MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { win.calm(); s.pick(seg.modelData.k) } }
                Tip { on: m.containsMouse; text: seg.modelData.tip || "" } } } }
}
