// Ausklappbare Mini-Fassung des Notizbuchs: schnell durchscrollen, Seite antippen, weiterschreiben
import QtQuick
import Nocta.Design
import Nocta.Notes

Item {
    id: s
    property var canvas
    property bool shown: false
    property int menuFor: -1
    signal paper(int page)
    readonly property real x0: 10 // schwebt wie die Werkzeuge
    width: 190; y: 10; height: parent.height - 20
    x: shown ? x0 : -width - 30
    visible: x > -width - 28
    Behavior on x { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    Glass { canvas: s.canvas; radius: Theme.radiusXl }
    onShownChanged: { menuFor = -1; if (shown) list.positionViewAtIndex(canvas.currentPage, ListView.Center) }
    MouseArea { anchors.fill: parent; onWheel: (w) => w.accepted = true }
    ListView {
        id: list
        anchors.fill: parent; anchors.topMargin: 8; anchors.bottomMargin: 8
        clip: true; spacing: 12; cacheBuffer: 300
        model: s.canvas.pageCount
        reuseItems: true
        delegate: Item {
            id: d
            required property int index
            readonly property bool on: index === s.canvas.currentPage
            width: list.width; height: pic.height + 24
            Rectangle {
                anchors.fill: pic; anchors.margins: -3; radius: 5; color: "transparent"
                border.width: d.on ? 3 : 1; border.color: d.on ? Theme.colorAccent : Theme.colorEdgeLightSoft
                Behavior on border.color { ColorAnimation { duration: Theme.durationHover } }
            }
            PageThumb { id: pic; canvas: s.canvas; page: d.index; x: 24; y: 3; width: 136; height: width * Math.min(1.7, ratio) }
            Label { anchors.horizontalCenter: pic.horizontalCenter; anchors.bottom: parent.bottom; dim: !d.on; text: d.index + 1 }
            MouseArea {
                anchors.fill: parent; acceptedButtons: Qt.LeftButton | Qt.RightButton
                onClicked: (m) => { if (m.button === Qt.RightButton) s.menuFor = d.index; else { s.menuFor = -1; s.canvas.goToPage(d.index) } }
                onPressAndHold: s.menuFor = d.index
            }
            IconButton { anchors.right: pic.right; anchors.top: pic.top; width: 32; height: 32; iconSize: 18; icon: "more"; iconColor: Theme.colorGlowLagoon; tip: qsTr("Seite bearbeiten"); onClicked: s.menuFor = s.menuFor === d.index ? -1 : d.index }
            Rectangle {
                visible: s.menuFor === d.index; z: 5
                anchors.centerIn: pic; width: 124; height: 126; radius: Theme.radiusMd; color: "#F41E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
                MouseArea { anchors.fill: parent }
                Grid {
                    columns: 3; anchors.centerIn: parent
                    IconButton { icon: "up"; tip: qsTr("Nach vorn schieben"); enabled: d.index > 0; onClicked: { s.menuFor = d.index - 1; s.canvas.movePage(d.index, d.index - 1) } }
                    IconButton { icon: "down"; tip: qsTr("Nach hinten schieben"); enabled: d.index < s.canvas.pageCount - 1; onClicked: { s.menuFor = d.index + 1; s.canvas.movePage(d.index, d.index + 1) } }
                    IconButton { icon: "paper"; tip: qsTr("Papier ändern"); onClicked: { s.menuFor = -1; s.paper(d.index) } }
                    IconButton { icon: "duplicate"; tip: qsTr("Verdoppeln"); onClicked: { s.menuFor = -1; s.canvas.duplicatePage(d.index) } }
                    IconButton { icon: "paperplus"; tip: qsTr("Seite dahinter einfügen"); onClicked: { s.menuFor = -1; s.canvas.addPage(d.index) } }
                    IconButton { icon: "trash"; iconColor: Theme.colorDanger; tip: qsTr("Seite löschen"); onClicked: { s.menuFor = -1; s.canvas.deletePage(d.index) } }
                }
            }
        }
    }
}
