// Schrittleiste links: Punkt + Titel je Schritt, erledigte Schritte mit Haken, der aktuelle
// leuchtet. Eine Linie verbindet die Punkte und füllt sich mit dem Fortschritt.
import QtQuick
import Nocta.Design

Item {
    id: st
    property var titles: []
    property int current: 0
    readonly property int rowH: 44
    implicitHeight: titles.length * rowH

    // Verbindungslinie (Grund + gefüllter Teil)
    Rectangle {
        x: 11; y: st.rowH / 2; width: 2; height: (st.titles.length - 1) * st.rowH
        radius: 1; color: Theme.colorEdgeLightSoft
        Rectangle {
            width: 2; radius: 1; color: Theme.colorAccent
            height: st.current * st.rowH
            Behavior on height { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeStandard } }
        }
    }
    Repeater {
        model: st.titles
        delegate: Item {
            id: row
            required property string modelData
            required property int index
            readonly property bool done: index < st.current
            readonly property bool active: index === st.current
            y: index * st.rowH; width: st.width; height: st.rowH
            Rectangle { // Leuchten hinter dem aktiven Punkt
                anchors.centerIn: dot; width: 30; height: 30; radius: 15
                color: Theme.colorAccent; opacity: row.active ? 0.22 : 0
                scale: row.active ? 1 : 0.4
                Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } }
                Behavior on scale { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
            }
            Rectangle {
                id: dot
                x: 2; anchors.verticalCenter: parent.verticalCenter
                width: 20; height: 20; radius: 10
                color: row.done || row.active ? Theme.colorAccent : Theme.colorSurfaceSunken
                border.width: row.done || row.active ? 0 : 1; border.color: Theme.colorEdgeLightSoft
                Behavior on color { ColorAnimation { duration: Theme.durationNormal } }
                NGlyph { anchors.centerIn: parent; name: "check"; width: 14; height: 14; color: Theme.colorTextOnAccent; visible: row.done }
                Text {
                    anchors.centerIn: parent; visible: !row.done
                    text: row.index + 1
                    color: row.active ? Theme.colorTextOnAccent : Theme.colorTextTertiary
                    font.family: Theme.fontFamily; font.pixelSize: 11; font.weight: Font.DemiBold
                }
            }
            Text {
                x: 36; anchors.verticalCenter: parent.verticalCenter
                text: row.modelData
                color: row.active ? Theme.colorTextPrimary : row.done ? Theme.colorTextSecondary : Theme.colorTextTertiary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                font.weight: row.active ? Font.DemiBold : Font.Normal
                Behavior on color { ColorAnimation { duration: Theme.durationNormal } }
            }
        }
    }
}
