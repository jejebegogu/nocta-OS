// Umschalten zwischen Kacheln und Liste; das Symbol zeigt die Ansicht, die ein Klick bringt (D-225)
import QtQuick
import Nocta.Design

Rectangle {
    id: b
    required property var view
    width: 30; height: 30; radius: Theme.radiusMd
    implicitWidth: width; implicitHeight: height
    color: m.containsMouse ? Theme.colorStateHover : "transparent"
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    Accessible.role: Accessible.Button; Accessible.name: view.list ? qsTr("Als Kacheln anzeigen") : qsTr("Als Liste anzeigen")
    NGlyph { anchors.centerIn: parent; width: 18; height: 18; name: b.view.list ? "grid" : "list"; color: Theme.colorTextPrimary }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; onClicked: b.view.list = !b.view.list }
}
