// Tasten eines Kürzels als kleine Kacheln; `keys` sind schon übersetzte Namen (KeyNames.qml)
import QtQuick
import Nocta.Design

Row {
    id: row
    property var keys: []
    property bool live: false
    spacing: 4
    Repeater {
        model: row.keys
        Rectangle {
            required property string modelData
            implicitWidth: Math.max(24, kt.implicitWidth + 14); implicitHeight: 24; radius: Theme.radiusSm
            color: Qt.rgba(1, 1, 1, 0.08); border.width: 1; border.color: Theme.colorEdgeLightSoft
            Text { id: kt; anchors.centerIn: parent; text: parent.modelData; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold }
        }
    }
    Text {
        visible: row.keys.length === 0
        text: row.live ? qsTr("Tasten drücken …") : qsTr("Aus")
        color: row.live ? Theme.colorAccent : Theme.colorTextTertiary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
        anchors.verticalCenter: parent.verticalCenter
    }
}
