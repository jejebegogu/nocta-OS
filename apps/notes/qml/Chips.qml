// Auswahl aus wenigen Möglichkeiten; die Markierung dehnt sich zum neuen Ziel
import QtQuick
import Nocta.Design

Flow {
    id: f
    property var model: []   // [{value, label, icon?}]
    property var current
    property bool tight: false // untereinander, volle Breite
    // Breite in einer Zeile; implicitWidth eines Flow folgt der jetzigen Breite
    readonly property real line: { let w = 0; for (let i = 0; i < children.length; i++) if (children[i] && children[i].width > 0) w += children[i].width + spacing; return Math.max(0, w - spacing) }
    signal picked(var value)
    spacing: 6
    Repeater {
        model: f.model
        delegate: Rectangle {
            id: c
            required property var modelData
            readonly property bool on: modelData.value === f.current
            width: f.tight ? f.width : r.implicitWidth + 24; height: 34; radius: 17
            color: on ? Theme.colorStateSelected : m.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.05)
            border.width: 1; border.color: on ? Theme.colorAccent : Theme.colorEdgeLightSoft
            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            scale: m.pressed ? 0.94 : 1
            Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
            Row {
                id: r; anchors.centerIn: parent; spacing: 6
                Icon { visible: !!c.modelData.icon; name: c.modelData.icon || ""; width: 18; height: 18; color: c.on ? Theme.colorAccent : Theme.colorTextSecondary; anchors.verticalCenter: parent.verticalCenter }
                Label { text: c.modelData.label; color: c.on ? Theme.colorTextPrimary : Theme.colorTextSecondary; anchors.verticalCenter: parent.verticalCenter }
            }
            MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; onClicked: f.picked(c.modelData.value) }
            Accessible.role: Accessible.RadioButton; Accessible.name: modelData.label
        }
    }
}
