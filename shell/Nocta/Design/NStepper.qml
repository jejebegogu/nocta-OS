// Zahlenfeld mit − / +: Wert ändern sich sofort sichtbar, übernommen wird erst nach einer
// kurzen Pause (committed), damit nicht jeder Klick eine Systemänderung auslöst.
import QtQuick
import QtQuick.Layouts

Rectangle {
    id: s
    property int value: 0
    property int from: 0
    property int to: 100
    property int step: 1
    property string unit: ""
    signal committed(int value)
    property int shown: value
    onValueChanged: if (!commitTimer.running && !input.activeFocus) shown = value
    implicitWidth: 150; implicitHeight: 30
    radius: Theme.radiusMd
    color: Qt.rgba(1, 1, 1, 0.06)
    border.width: input.activeFocus ? 2 : 1
    border.color: input.activeFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft
    opacity: enabled ? 1 : 0.45

    function bump(d) { shown = Math.max(from, Math.min(to, shown + d)); commitTimer.restart() }
    Timer { id: commitTimer; interval: 700; onTriggered: if (s.shown !== s.value) s.committed(s.shown) }

    component Btn: Rectangle {
        id: b
        property string sign
        signal hit()
        Layout.preferredWidth: 28; Layout.fillHeight: true; Layout.margins: 2
        radius: Theme.radiusSm
        color: bm.pressed ? Theme.colorStatePressed : (bm.containsMouse ? Theme.colorStateHover : "transparent")
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        scale: bm.pressed ? 0.9 : 1
        Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        Text { anchors.centerIn: parent; text: b.sign; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: 16 }
        MouseArea {
            id: bm; anchors.fill: parent; hoverEnabled: true
            onClicked: b.hit()
            onPressAndHold: rep.start()
            onReleased: rep.stop()
            Timer { id: rep; interval: 70; repeat: true; onTriggered: b.hit() }
        }
    }
    RowLayout {
        anchors.fill: parent; spacing: 0
        Btn { sign: "−"; onHit: s.bump(-s.step) }
        TextInput {
            id: input
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: s.shown + (s.unit && !activeFocus ? " " + s.unit : "")
            color: Theme.colorTextPrimary; selectionColor: Theme.colorAccentSubtle
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            validator: IntValidator { bottom: s.from; top: s.to }
            selectByMouse: true
            onActiveFocusChanged: if (activeFocus) { text = String(s.shown); selectAll() }
            onEditingFinished: { const v = parseInt(text); if (!isNaN(v)) { s.shown = Math.max(s.from, Math.min(s.to, v)); commitTimer.restart() } focus = false }
        }
        Btn { sign: "+"; onHit: s.bump(s.step) }
    }
}
