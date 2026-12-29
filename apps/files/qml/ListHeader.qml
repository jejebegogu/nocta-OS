// Kopf der Liste (D-225): Klick auf eine Spalte sortiert, noch einer dreht um. Gibt den Zeilen
// (FileColumns.qml) die Breiten vor; in schmalen Fenstern fallen Spalten weg.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

Item {
    id: h
    required property var view
    readonly property real dateW: 160
    readonly property real typeW: width > 620 ? 150 : 0
    readonly property real sizeW: width > 460 ? 84 : 0
    readonly property real nameX: 44
    readonly property real nameW: width - nameX - dateW - typeW - sizeW - 20
    Layout.fillWidth: true; Layout.preferredHeight: view.list ? 30 : 0
    Layout.leftMargin: Theme.spacingSm; Layout.rightMargin: Theme.spacingSm
    visible: view.list
    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.colorDivider }

    component Head: Rectangle {
        id: c
        property string key
        property bool end: false         // rechtsbündig wie die Zahlen darunter
        readonly property bool on: h.view.sortKey === key
        height: 24; y: 3; radius: Theme.radiusSm; visible: width > 0
        color: m.containsMouse ? Theme.colorStateHover : "transparent"
        Text {
            anchors { left: parent.left; right: parent.right; leftMargin: 8; rightMargin: 8; verticalCenter: parent.verticalCenter }
            horizontalAlignment: c.end ? Text.AlignRight : Text.AlignLeft; elide: Text.ElideRight
            text: h.view.label(c.key) + (c.on ? (h.view.descending ? " ↓" : " ↑") : "")
            color: c.on ? Theme.colorAccent : Theme.colorTextTertiary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.DemiBold
        }
        MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; onClicked: h.view.sortBy(c.key) }
        Accessible.role: Accessible.ColumnHeader; Accessible.name: h.view.label(key)
    }
    Head { key: "name"; x: h.nameX - 8; width: h.nameW + 8 }
    Head { key: h.view.dateKey; x: h.nameX + h.nameW; width: h.dateW }
    Head { key: "type"; x: h.nameX + h.nameW + h.dateW; width: h.typeW }
    Head { key: "size"; x: h.nameX + h.nameW + h.dateW + h.typeW; width: h.sizeW; end: true }
}
