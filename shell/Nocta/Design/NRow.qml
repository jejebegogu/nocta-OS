// Eine Einstellungszeile: Titel, optional Untertitel, rechts ein beliebiges Steuerelement.
import QtQuick
import QtQuick.Layouts

Item {
    id: r
    property string title
    property string subtitle: ""
    property bool divider: true
    default property alias control: slot.data
    Layout.fillWidth: true
    implicitHeight: Math.max(48, texts.implicitHeight + 20)
    ColumnLayout {
        id: texts
        anchors.left: parent.left; anchors.leftMargin: Theme.spacingLg
        anchors.right: slot.left; anchors.rightMargin: Theme.spacingLg
        anchors.verticalCenter: parent.verticalCenter
        spacing: 2
        Text {
            text: r.title; color: Theme.colorTextPrimary; elide: Text.ElideRight; Layout.fillWidth: true
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
        }
        Text {
            visible: r.subtitle !== ""; text: r.subtitle; color: Theme.colorTextTertiary
            wrapMode: Text.Wrap; Layout.fillWidth: true
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
        }
    }
    Item {
        id: slot
        anchors.right: parent.right; anchors.rightMargin: Theme.spacingLg
        anchors.verticalCenter: parent.verticalCenter
        width: childrenRect.width; height: childrenRect.height
    }
    Rectangle {
        visible: r.divider
        anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
        anchors.leftMargin: Theme.spacingLg
        height: 1; color: Theme.colorDivider
    }
}
