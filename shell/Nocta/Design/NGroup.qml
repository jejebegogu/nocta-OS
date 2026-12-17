// Gruppe von Zeilen auf einer eingelassenen Glasplatte (Radius lg, Lichtkante oben).
import QtQuick
import QtQuick.Layouts

Rectangle {
    id: g
    default property alias rows: col.data
    property string title: ""
    Layout.fillWidth: true
    implicitHeight: col.implicitHeight + (title ? 26 : 0)
    color: "transparent"
    Text {
        visible: g.title !== ""
        text: g.title
        color: Theme.colorTextTertiary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
        font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
        x: Theme.spacingXs
    }
    Rectangle {
        y: g.title ? 22 : 0
        width: parent.width; height: col.implicitHeight
        radius: Theme.radiusLg
        color: Qt.rgba(0, 0, 0, 0.16)
        border.width: 1; border.color: Theme.colorEdgeLightSoft
        ColumnLayout { id: col; width: parent.width; spacing: 0 }
    }
}
