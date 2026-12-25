// Gruppe von Zeilen auf einer eingelassenen Glasplatte (Radius lg, Lichtkante oben). Neben dem
// Titel läuft ein Trennstrich bis zum Rand, damit sich die Gruppen einer Seite klar absetzen.
import QtQuick
import QtQuick.Layouts

Rectangle {
    id: g
    default property alias rows: col.data
    property string title: ""
    Layout.fillWidth: true
    implicitHeight: col.implicitHeight + (title ? 34 : 0)
    color: "transparent"
    Text {
        id: heading
        visible: g.title !== ""
        text: g.title
        color: Theme.colorTextSecondary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
        font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
        x: Theme.spacingXs; y: Theme.spacingSm
        width: Math.min(implicitWidth, g.width - 2 * Theme.spacingXs); elide: Text.ElideRight
    }
    Rectangle { // Trennstrich
        visible: heading.visible && width > 0
        anchors.verticalCenter: heading.verticalCenter
        anchors.left: heading.right; anchors.leftMargin: Theme.spacingMd
        anchors.right: parent.right; anchors.rightMargin: Theme.spacingXs
        height: 1; color: Theme.colorBorderStrong
    }
    Rectangle {
        y: g.title ? 34 : 0
        width: parent.width; height: col.implicitHeight
        radius: Theme.radiusLg
        color: Qt.rgba(0, 0, 0, 0.16)
        border.width: 1; border.color: Theme.colorEdgeLightSoft
        ColumnLayout { id: col; width: parent.width; spacing: 0 }
    }
}
