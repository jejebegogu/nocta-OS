// Scrollbereich: Mausrad und Touchpad weich, Finger zieht, die Maus nicht (sonst ließen sich Einträge nicht ziehen)
import QtQuick
import Nocta.Design
Flickable {
    id: f
    property real goal: 0
    property bool bar: true
    readonly property real most: Math.max(0, contentHeight - height)
    interactive: Doc.touch && most > 0
    boundsBehavior: Flickable.StopAtBounds; clip: true; contentWidth: width
    onMostChanged: if (contentY > most) contentY = most
    function to(y) { y = Math.max(0, Math.min(most, y)); goal = y; if (Theme.motionFactor > 0) { run.to = y; run.restart() } else contentY = y }
    function see(y) { if (y < contentY || y > contentY + height - 40) to(y - height / 2) }
    NumberAnimation { id: run; target: f; property: "contentY"; duration: Theme.durationNormal; easing.type: Easing.OutCubic }
    WheelHandler {
        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
        onWheel: e => {
            if (e.modifiers & Qt.ControlModifier) return
            if (e.pixelDelta.y) { run.stop(); f.contentY = Math.max(0, Math.min(f.most, f.contentY - e.pixelDelta.y)); return }
            f.to((run.running ? f.goal : f.contentY) - e.angleDelta.y * 0.9)
        }
    }
    Rectangle {
        parent: f; visible: f.bar && f.most > 1; z: 20
        anchors.right: parent.right; anchors.rightMargin: 3; width: sm.containsMouse || sm.pressed ? 9 : 6; radius: width / 2
        height: Math.max(36, f.height * f.height / Math.max(1, f.contentHeight)); y: f.most > 0 ? 3 + (f.height - height - 6) * f.contentY / f.most : 0
        color: Qt.rgba(1, 1, 1, sm.pressed ? 0.5 : sm.containsMouse ? 0.38 : 0.2)
        Behavior on width { NumberAnimation { duration: Theme.durationHover } }
        MouseArea { id: sm; property real from; anchors { fill: parent; margins: -4 } hoverEnabled: true; preventStealing: true
            onPressed: e => { run.stop(); from = e.y }
            onPositionChanged: e => { if (pressed) f.contentY = Math.max(0, Math.min(f.most, f.contentY + (e.y - from) * f.most / Math.max(1, f.height - parent.height - 6))) } }
    }
}
