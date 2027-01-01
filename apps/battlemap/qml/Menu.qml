// Kontextmenü: rows [{n, g?: Symbol, dot?: Farbe, danger?, f} | {sep: true}]
import QtQuick
import Nocta.Design
Item {
    id: m
    property var rows: []
    property point at
    visible: rows.length > 0; anchors.fill: parent
    function open(p, r) { at = p; rows = r; flick.contentY = 0 }
    function close() { rows = [] }
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onPressed: m.close(); onWheel: e => e.accepted = true }
    Card { width: 262; height: Math.min(m.height - 16, list.height + 12); x: Math.max(8, Math.min(m.width - width - 8, m.at.x)); y: Math.max(8, Math.min(m.height - height - 8, m.at.y)); radius: Theme.radiusMd
        scale: m.visible ? 1 : 0.95; Behavior on scale { NumberAnimation { duration: Theme.durationFast } }
        Flickable { id: flick; anchors { fill: parent; margins: 6 } contentHeight: list.height; clip: true; boundsBehavior: Flickable.StopAtBounds
            Column { id: list; width: parent.width
                Repeater { model: m.rows
                    Item { id: r; required property var modelData; width: list.width; height: modelData.sep ? 9 : 30
                        Rectangle { visible: !!r.modelData.sep; y: 4; width: parent.width; height: 1; color: Theme.colorDivider }
                        Rectangle { visible: !r.modelData.sep; anchors.fill: parent; radius: Theme.radiusSm; color: !h.containsMouse ? "transparent" : r.modelData.danger ? Qt.alpha(Theme.colorDanger, 0.2) : "#22ffffff" }
                        Glyph { visible: !!r.modelData.g; x: 8; anchors.verticalCenter: parent.verticalCenter; name: r.modelData.g || ""; color: r.modelData.danger ? Theme.colorDanger : Theme.colorTextSecondary }
                        Rectangle { visible: !!r.modelData.dot; x: 9; anchors.verticalCenter: parent.verticalCenter; width: 14; height: 14; radius: 7; color: r.modelData.dot || "white" }
                        Txt { visible: !r.modelData.sep; x: 34; height: parent.height; width: parent.width - 40; elide: Text.ElideRight; text: r.modelData.n || ""; color: r.modelData.danger ? Theme.colorDanger : Theme.colorTextPrimary }
                        MouseArea { id: h; anchors.fill: parent; enabled: !r.modelData.sep; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { const f = r.modelData.f; m.close(); if (f) f() } } } } } } }
}
