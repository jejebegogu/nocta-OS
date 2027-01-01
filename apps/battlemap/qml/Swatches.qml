// Farbwahl: feste Töne und ein Feld für einen eigenen Hex-Wert
import QtQuick
import Nocta.Design
Flow {
    id: s
    property color value
    property var tones: ["#ff4a3a", "#ff8a2a", "#ffd866", "#7ddc5a", "#3fbf6a", "#5ee8d2", "#4fd8ff", "#5b7bff", "#a347ff", "#ff6fd0", "#c98f5e", "#ffffff", "#8fa4a9", "#101820"]
    signal pick(string c)
    spacing: 6
    Repeater { model: s.tones
        Rectangle { required property string modelData; width: 22; height: 22; radius: 11; color: modelData; border { width: Qt.colorEqual(s.value, modelData) ? 3 : 1; color: Qt.colorEqual(s.value, modelData) ? "white" : "#55ffffff" }
            scale: m.containsMouse ? 1.15 : 1; Behavior on scale { NumberAnimation { duration: Theme.durationHover } }
            MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { win.calm(); s.pick(parent.modelData) } } } }
    Field { width: 84; value: String(s.value); tip: qsTr("Eigene Farbe als Hex-Wert, z. B. #a347ff"); onDone: t => { const c = t.trim().replace(/^#?/, "#"); if (/^#[0-9a-f]{6}$/i.test(c)) s.pick(c) } }
}
