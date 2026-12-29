// Glaskarte über dem Fenster mit Titel, scrollendem Inhalt und Knopfzeile
import QtQuick
import Nocta.Design

Item {
    id: s
    property string title
    property real cardWidth: 460
    default property alias content: col.data
    property alias buttons: foot.data
    readonly property real contentWidth: col.width
    signal closed()
    anchors.fill: parent
    visible: false; z: 100
    function open() { visible = true; show.restart(); forceActiveFocus() }
    function close() { if (!visible) return; visible = false; closed() }
    Keys.onEscapePressed: close()
    ParallelAnimation {
        id: show
        NumberAnimation { target: card; property: "scale"; from: 0.94; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        NumberAnimation { target: s; property: "opacity"; from: 0; to: 1; duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
    }
    Rectangle { anchors.fill: parent; anchors.margins: device.android ? -400 : 0; color: Qt.rgba(0, 0, 0, 0.34) } // auch unter Status- und Gestenleiste
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onClicked: s.close(); onWheel: (w) => w.accepted = true }
    Rectangle {
        id: card
        anchors.centerIn: parent
        width: Math.min(s.cardWidth, parent.width - 24)
        height: Math.min(parent.height - 24, head.height + col.implicitHeight + (foot.children.length ? 68 : 20))
        radius: Theme.radiusXl; color: "#F41E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
        Item {
            id: head
            width: parent.width; height: 56
            Text {
                anchors { left: parent.left; leftMargin: 20; right: x.left; verticalCenter: parent.verticalCenter }
                text: s.title; elide: Text.ElideRight; color: Theme.colorTextPrimary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold
            }
            IconButton { id: x; icon: "close"; iconSize: 18; tip: qsTr("Schließen"); anchors { right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter } onClicked: s.close() }
        }
        Flickable {
            anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: parent.bottom; leftMargin: 20; rightMargin: 20; bottomMargin: foot.children.length ? 64 : 16 }
            contentHeight: col.implicitHeight; clip: true; boundsBehavior: Flickable.StopAtBounds
            Column { id: col; width: parent.width; spacing: Theme.spacingMd }
        }
        Row { id: foot; spacing: 10; anchors { right: parent.right; bottom: parent.bottom; margins: 16 } transformOrigin: Item.BottomRight; scale: Math.min(1, (card.width - 32) / Math.max(1, width)) }
    }
}
