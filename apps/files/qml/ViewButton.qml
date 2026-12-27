// Knopf für Sortieren und Filtern: zeigt die Sortierung, ein Punkt den aktiven Filter (D-201)
import QtQuick
import Nocta.Design

Rectangle {
    id: b
    required property var view
    property bool wide: true
    signal clicked()
    width: wide ? t.implicitWidth + 40 : 30; height: 30; radius: Theme.radiusMd
    implicitWidth: width; implicitHeight: height
    color: m.containsMouse ? Theme.colorStateHover : "transparent"
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    Accessible.role: Accessible.Button; Accessible.name: qsTr("Sortieren und filtern")
    NGlyph { id: g; x: 6; anchors.verticalCenter: parent.verticalCenter; width: 18; height: 18; name: "filter"; color: b.view.filtered ? Theme.colorAccent : Theme.colorTextPrimary }
    Rectangle { visible: b.view.filtered; x: 20; y: 5; width: 6; height: 6; radius: 3; color: Theme.colorAccent }
    Text {
        id: t; visible: b.wide; anchors.left: g.right; anchors.leftMargin: 6; anchors.verticalCenter: parent.verticalCenter
        text: b.view.direction(b.view.sortKey, b.view.descending)
        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.Medium
    }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; onClicked: b.clicked() }
}
