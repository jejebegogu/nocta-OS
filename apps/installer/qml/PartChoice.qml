// Auswahlzeile „Was soll Nocta ersetzen?“: ganze Platte oder eine Partition (Dual Boot, D-034).
// Gesperrte Zeilen (Windows, EFI, eingehängt, zu klein) sind sichtbar, aber nicht wählbar.
import QtQuick
import Nocta.Design

Item {
    id: c
    property string title
    property string subtitle: ""
    property bool selected: false
    property bool locked: false
    property bool divider: true
    signal picked()
    width: parent ? parent.width : 400
    implicitHeight: Math.max(52, texts.implicitHeight + 20)
    opacity: locked ? 0.5 : 1

    Rectangle {
        anchors.fill: parent; anchors.margins: 2; radius: Theme.radiusMd
        color: c.selected ? Qt.rgba(0.16, 0.62, 0.56, 0.16) : ma.containsMouse && !c.locked ? Qt.rgba(1, 1, 1, 0.06) : "transparent"
        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    }
    // Auswahlpunkt
    Rectangle {
        id: dot
        x: Theme.spacingLg; anchors.verticalCenter: parent.verticalCenter
        width: 18; height: 18; radius: 9; color: "transparent"
        border.width: 2; border.color: c.selected ? Theme.colorAccent : Theme.colorTextTertiary
        Rectangle { anchors.centerIn: parent; width: 8; height: 8; radius: 4; color: Theme.colorAccent; visible: c.selected }
    }
    Column {
        id: texts
        anchors.left: dot.right; anchors.leftMargin: Theme.spacingMd
        anchors.right: parent.right; anchors.rightMargin: Theme.spacingLg
        anchors.verticalCenter: parent.verticalCenter
        spacing: 2
        Text { width: parent.width; elide: Text.ElideRight; text: c.title; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium }
        Text { visible: c.subtitle !== ""; width: parent.width; wrapMode: Text.Wrap; text: c.subtitle; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1 }
    }
    Rectangle {
        visible: c.divider
        anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; anchors.leftMargin: Theme.spacingLg
        height: 1; color: Theme.colorDivider
    }
    MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; enabled: !c.locked; cursorShape: Qt.PointingHandCursor; onClicked: c.picked() }
}
