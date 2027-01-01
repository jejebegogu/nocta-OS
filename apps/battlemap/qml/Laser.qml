// Laserpointer mit Schweif; Punkt in Bildpunkten der Map
import QtQuick
Item {
    id: l
    property var view
    property bool on
    property point at
    property var trail: []
    visible: on || trail.length > 1
    Timer { interval: 16; repeat: true; running: l.visible; onTriggered: { const t = l.trail.slice(l.on && l.trail.length < 22 ? 0 : 1); if (l.on) t.push(Qt.point(l.at.x, l.at.y)); l.trail = t } }
    Repeater { model: 22
        Rectangle { required property int index
            readonly property var p: l.trail[l.trail.length - 22 + index]
            readonly property real k: (index + 1) / 22
            visible: !!p; width: 4 + 12 * k; height: width; radius: width / 2; color: Qt.rgba(1, 0.16, 0.12, 0.08 + 0.5 * k * k)
            x: p ? l.view.shift.x + p.x * l.view.zoom - width / 2 : 0; y: p ? l.view.shift.y + p.y * l.view.zoom - height / 2 : 0 } }
    Item { visible: l.on; x: l.view.shift.x + l.at.x * l.view.zoom; y: l.view.shift.y + l.at.y * l.view.zoom
        Repeater { model: [44, 30, 20]; Rectangle { required property real modelData; anchors.centerIn: parent; width: modelData; height: width; radius: width / 2; color: "#30ff2a20" } }
        Rectangle { anchors.centerIn: parent; width: 12; height: 12; radius: 6; color: "#ffe9e6"; border { width: 2.5; color: "#ff2a20" } } }
}
