import QtQuick
import Nocta.Design

Rectangle {
    id: b
    property string family: Theme.fontFamily
    property string label
    property string icon: ""
    property bool main: false
    property bool danger: false
    property bool bare: false // nur das Symbol
    signal clicked()
    implicitWidth: row.implicitWidth + 28; implicitHeight: 36; radius: Theme.radiusMd
    opacity: enabled ? 1 : 0.4
    readonly property color base: main ? Theme.colorAccent : danger ? Theme.colorDanger : Qt.rgba(1, 1, 1, 0.07)
    readonly property color ink: main ? Theme.colorTextOnAccent : danger ? Theme.colorTextOnDanger : Theme.colorTextPrimary
    color: m.containsMouse ? (main || danger ? Qt.lighter(base, 1.08) : Qt.rgba(1, 1, 1, 0.13)) : base
    border.width: main || danger ? 0 : 1; border.color: Theme.colorEdgeLightSoft
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    scale: m.pressed ? 0.95 : 1
    Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
    transform: Translate { y: m.containsMouse && !m.pressed ? -1.5 : 0; Behavior on y { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } } }
    Row {
        id: row; anchors.centerIn: parent; spacing: 8
        Icon { visible: b.icon !== ""; name: b.icon; color: b.ink; width: 18; height: 18; anchors.verticalCenter: parent.verticalCenter }
        Text { visible: !b.bare; text: b.label; color: b.ink; font.family: b.family; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold; anchors.verticalCenter: parent.verticalCenter }
    }
    MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; onClicked: b.clicked() }
    Accessible.role: Accessible.Button; Accessible.name: label
}
