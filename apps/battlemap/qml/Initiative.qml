// Reihenfolge im Kampf, unten über der Map
import QtQuick
import Nocta.Design
Card {
    id: c
    readonly property var k: board.combat
    readonly property bool running: k.round > 0
    property real most: 800
    visible: k.order.length > 0
    width: row.width + 20; height: 74; radius: 24
    Row { id: row; x: 10; anchors.verticalCenter: parent.verticalCenter; spacing: 10
        Column { anchors.verticalCenter: parent.verticalCenter; width: 62
            Txt { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: c.running ? qsTr("Runde") : qsTr("Kampf"); font.pixelSize: 11; color: Theme.colorTextTertiary }
            Txt { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: c.running ? c.k.round : "–"; font { pixelSize: 22; weight: Font.Bold } } }
        ListView { id: list; anchors.verticalCenter: parent.verticalCenter; orientation: ListView.Horizontal; height: 62; width: Math.min(contentWidth, Math.max(120, c.most - 330)); spacing: 4; clip: true; model: c.k.order; boundsBehavior: Flickable.StopAtBounds
            onModelChanged: Qt.callLater(() => positionViewAtIndex(c.k.at, ListView.Contain))
            delegate: Item { id: o; required property var modelData; width: 54; height: 62
                Rectangle { anchors.horizontalCenter: parent.horizontalCenter; y: 2; width: 44; height: 44; radius: 22; color: o.modelData.turn ? "#40ffe08a" : "transparent"; border { width: o.modelData.turn ? 3 : 1.5; color: o.modelData.turn ? "#ffe08a" : o.modelData.flag === "enemy" ? Theme.colorDanger : o.modelData.flag === "party" ? Theme.colorAccent : Theme.colorBorderStrong }
                    Image { anchors { fill: parent; margins: 4 } source: "image://token/" + o.modelData.img + "?r" + (o.modelData.dead ? "g" : ""); sourceSize: Qt.size(128, 128); mipmap: true; opacity: o.modelData.dead ? 0.5 : 1 } }
                Rectangle { x: parent.width - width; y: 0; width: Math.max(18, it.implicitWidth + 8); height: 18; radius: 9; color: "#f0101a20"; border { width: 1; color: Theme.colorBorderStrong } Txt { id: it; anchors.centerIn: parent; text: o.modelData.init; font { pixelSize: 11; weight: Font.Bold } } }
                Txt { y: 47; width: parent.width; height: 14; horizontalAlignment: Text.AlignHCenter; font.pixelSize: 10; elide: Text.ElideRight; text: o.modelData.name; color: o.modelData.turn ? "#ffe08a" : Theme.colorTextSecondary }
                MouseArea { id: om; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton; cursorShape: Qt.PointingHandCursor
                    onClicked: e => { win.calm(); if (e.button === Qt.RightButton) win.menu(mapToItem(null, e.x, e.y), [{ n: qsTr("Aus der Initiative nehmen"), g: "x", f: () => board.dropInit(o.modelData.id) }]); else win.goToken(o.modelData.id) } }
                Tip { on: om.containsMouse; text: o.modelData.name + "  " + o.modelData.init } } }
        Btn { anchors.verticalCenter: parent.verticalCenter; height: 44; kind: "primary"; text: c.running ? qsTr("Zug beenden") : qsTr("Kampf starten"); tip: qsTr("Umschalt und Enter"); onHit: win.endTurn() }
        IconBtn { anchors.verticalCenter: parent.verticalCenter; name: "tv"; on: win.partyOrder; tip: win.partyOrder ? qsTr("Reihenfolge steht auch am Fernseher") : qsTr("Reihenfolge am Fernseher zeigen"); onHit: win.partyOrder = !win.partyOrder }
        IconBtn { anchors.verticalCenter: parent.verticalCenter; name: "x"; tip: qsTr("Kampf beenden"); onHit: board.endCombat() } }
}
