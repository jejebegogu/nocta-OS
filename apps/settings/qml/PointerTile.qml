// Kachel mit einem Zeigerbild und seinem Namen, für die Rollen und für die Auswahl. picked() beim Antippen.
import QtQuick
import Nocta.Design

Rectangle {
    id: t
    property string label: ""
    property string note: ""     // zweite, leise Zeile
    property string preview: ""  // Pfad des Vorschaubilds
    property bool selected: false
    property bool marked: false  // Punkt oben rechts: selbst gewählt
    property int pictureSize: 40
    signal picked()
    implicitWidth: 104; implicitHeight: pictureSize + 48
    radius: Theme.radiusMd
    color: ma.pressed ? Theme.colorStatePressed : (selected ? Theme.colorStateSelected : Qt.rgba(1, 1, 1, ma.containsMouse ? 0.10 : 0.04))
    border.width: selected || activeFocus ? 2 : 1
    border.color: activeFocus ? Theme.colorFocusRing : (selected ? Theme.colorAccent : Theme.colorEdgeLightSoft)
    activeFocusOnTab: true
    Keys.onReturnPressed: t.picked()
    Keys.onSpacePressed: t.picked()
    Accessible.role: Accessible.Button; Accessible.name: label
    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
    Image {
        anchors.horizontalCenter: parent.horizontalCenter
        y: 8; width: t.pictureSize; height: t.pictureSize
        source: t.preview === "" ? "" : "file://" + t.preview.split("/").map(encodeURIComponent).join("/")
        asynchronous: true; fillMode: Image.PreserveAspectFit; smooth: true; mipmap: true
    }
    Rectangle {
        visible: t.marked
        anchors.right: parent.right; anchors.top: parent.top; anchors.margins: 7
        width: 7; height: 7; radius: 3.5; color: Theme.colorAccent
    }
    Column {
        anchors.left: parent.left; anchors.right: parent.right; anchors.margins: 6
        y: t.pictureSize + 12
        Text {
            width: parent.width; horizontalAlignment: Text.AlignHCenter; elide: Text.ElideMiddle
            text: t.label; textFormat: Text.PlainText; color: Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
        }
        Text {
            visible: text !== ""
            width: parent.width; horizontalAlignment: Text.AlignHCenter; elide: Text.ElideRight
            text: t.note; textFormat: Text.PlainText; color: Theme.colorTextTertiary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
        }
    }
    MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true; onClicked: t.picked() }
}
