// Knopf mit Symbol. Unter dem Zeiger hebt er sich kurz an; mit dem Finger mindestens 40 px groß.
import QtQuick
import Nocta.Design

Item {
    id: b
    property string icon
    property string tip: ""
    property bool checked: false
    property color tint: "transparent"
    property color iconColor: checked ? Theme.colorAccent : Theme.colorTextSecondary
    property real iconSize: 22
    signal clicked()
    signal held()
    implicitWidth: 40; implicitHeight: 40
    opacity: enabled ? 1 : 0.35
    Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
    Accessible.role: Accessible.Button; Accessible.name: tip
    Rectangle {
        anchors.fill: parent; anchors.margins: 2; radius: Theme.radiusMd
        color: b.checked ? Theme.colorStateSelected : m.pressed ? Theme.colorStatePressed : m.containsMouse ? Theme.colorStateHover : "transparent"
        border.width: b.checked ? 1 : 0; border.color: Theme.colorEdgeLightSoft
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    }
    Icon {
        anchors.centerIn: parent; anchors.verticalCenterOffset: b.checked ? -1 : 0
        width: b.iconSize; height: b.iconSize
        name: b.icon; color: b.iconColor; tint: b.tint
        scale: m.pressed ? 0.88 : (m.containsMouse || b.checked) ? 1.08 : 1
        Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
    }
    MouseArea {
        id: m; anchors.fill: parent; hoverEnabled: true
        onClicked: b.clicked()
        onPressAndHold: b.held()
    }
    // Name nach kurzem Warten, nur mit Maus oder schwebendem Stift
    Rectangle {
        visible: opacity > 0; opacity: m.containsMouse && !m.pressed && b.tip && wait.done ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
        z: 1000; width: t.implicitWidth + 18; height: 26; radius: Theme.radiusSm
        color: "#F21E2B35"; border.width: 1; border.color: Theme.colorEdgeLightSoft
        readonly property bool above: b.Window.height > 0 && b.mapToItem(null, 0, 0).y > b.Window.height - 120
        y: above ? -30 : b.height + 4
        x: { const g = b.mapToItem(null, 0, 0).x, c = (b.width - width) / 2; return Math.max(6 - g, Math.min(c, b.Window.width - g - width - 6)) }
        Text { id: t; anchors.centerIn: parent; text: b.tip; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1 }
    }
    Timer { id: wait; property bool done: false; interval: 550; running: m.containsMouse; onTriggered: done = true; onRunningChanged: if (running === false && !m.containsMouse) done = false }
}
