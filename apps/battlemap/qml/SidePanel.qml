// Rechts: Übersicht mit Ausschnitt, Kamera der Party, Ebenen und das Gewählte
import QtQuick
import Nocta.Design
Item {
    id: p
    Column { id: top; width: parent.width; spacing: 8
        Rectangle { width: parent.width; height: Math.min(168, board.map.w ? width * board.map.h / board.map.w : 110); radius: Theme.radiusMd; color: "#10181e"; clip: true
            MapView { id: mini; anchors.fill: parent; calm: true; mapId: board.cur; zoom: some ? Math.min(width / info.w, height / info.h) : 1; shift: some ? Qt.point((width - info.w * zoom) / 2, (height - info.h * zoom) / 2) : Qt.point(0, 0) }
            Rectangle { readonly property rect s: win.stage.seen; visible: mini.some; color: "#1a5ee8d2"; border { width: 2; color: Theme.colorAccent }
                x: Math.max(0, mini.shift.x + s.x * mini.zoom); y: Math.max(0, mini.shift.y + s.y * mini.zoom); width: Math.min(mini.width, mini.shift.x + (s.x + s.width) * mini.zoom) - x; height: Math.min(mini.height, mini.shift.y + (s.y + s.height) * mini.zoom) - y }
            Rectangle { visible: mini.some && win.partyOpen && board.live === board.cur && win.cam.mode !== "follow"; readonly property rect s: win.partySeen; color: "transparent"; border { width: 1.5; color: "#b9a0ff" }
                x: Math.max(0, mini.shift.x + s.x * mini.zoom); y: Math.max(0, mini.shift.y + s.y * mini.zoom); width: Math.min(mini.width, mini.shift.x + (s.x + s.width) * mini.zoom) - x; height: Math.min(mini.height, mini.shift.y + (s.y + s.height) * mini.zoom) - y }
            MouseArea { anchors.fill: parent; enabled: mini.some; function go(e) { win.stage.center((e.x - mini.shift.x) / mini.zoom, (e.y - mini.shift.y) / mini.zoom) } onPressed: e => { win.calm(); go(e) } onPositionChanged: e => go(e) } }
        Row { spacing: 6
            Segments { cell: (p.width - 92) / 3; value: win.cam.mode; onPick: k => win.setCam(k)
                rows: [{ k: "fit", n: qsTr("Ganz"), tip: qsTr("Der Fernseher zeigt die ganze Map") }, { k: "follow", n: qsTr("Folgt"), tip: qsTr("Der Fernseher zeigt, was du gerade siehst") }, { k: "still", n: qsTr("Fest"), tip: qsTr("Der Fernseher bleibt stehen, egal wohin du scrollst") }] }
            Btn { width: 78; text: qsTr("TV her"); tip: qsTr("Den Fernseher auf deinen Ausschnitt holen und dort festhalten (P)"); onHit: win.bringTv() } }
        Row { width: parent.width; height: 28
            Txt { width: parent.width - 56; height: 28; text: qsTr("Ebenen"); font.weight: Font.DemiBold }
            IconBtn { name: "hide"; tip: qsTr("Neue Nebel-Ebene"); enabled: mini.some; onHit: board.addLayer("fog") }
            IconBtn { name: "layers"; tip: qsTr("Neue Ebene für Tokens"); enabled: mini.some; onHit: board.addLayer("items") } } }
    ListView {
        id: layers
        anchors { top: top.bottom; topMargin: 4; left: parent.left; right: parent.right } height: Math.min(contentHeight, Math.max(102, Math.min(238, p.height * 0.26))); clip: true; spacing: 2; model: board.layers; boundsBehavior: Flickable.StopAtBounds
        delegate: Rectangle { id: l
            required property var row
            width: ListView.view.width; height: 32; radius: Theme.radiusSm; color: row.cur ? Qt.alpha(Theme.colorAccent, 0.18) : lm.containsMouse ? "#18ffffff" : "transparent"
            MouseArea { id: lm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton; cursorShape: Qt.PointingHandCursor; onClicked: e => { win.calm(); board.layer = l.row.id; if (e.button === Qt.RightButton) p.layerMenu(l.row, mapToItem(null, e.x, e.y)) } onDoubleClicked: p.rename(l.row) }
            IconBtn { x: 2; y: 2; name: l.row.visible ? "eye" : "noeye"; tip: l.row.kind === "fog" ? (l.row.visible ? qsTr("Nebel an. Klick: für die Party ausblenden") : qsTr("Nebel aus")) : (l.row.visible ? qsTr("Sichtbar. Klick: vor der Party verstecken") : qsTr("Nur du siehst das")); tint: l.row.visible ? Theme.colorAccent : Theme.colorTextTertiary; onHit: board.setLayerProp(l.row.id, "visible", !l.row.visible) }
            Glyph { x: 34; anchors.verticalCenter: parent.verticalCenter; width: 14; height: 14; name: l.row.room ? "room" : l.row.kind === "fog" ? "hide" : "layers"; color: Theme.colorTextTertiary }
            Txt { x: 54; height: parent.height; width: parent.width - x - 60; text: l.row.name + (l.row.n ? "  " + l.row.n : ""); elide: Text.ElideRight; color: l.row.visible ? Theme.colorTextPrimary : Theme.colorTextTertiary }
            Row { anchors { right: parent.right; rightMargin: 2; verticalCenter: parent.verticalCenter }
                IconBtn { visible: l.row.kind === "fog"; name: "light"; on: l.row.light; tip: l.row.light ? qsTr("Adaptive FOW: Tokens decken auf, was sie sehen") : qsTr("Adaptive FOW einschalten"); onHit: board.setLayerProp(l.row.id, "light", !l.row.light) }
                IconBtn { name: "dots"; tip: qsTr("Mehr"); onHit: p.layerMenu(l.row, mapToItem(null, 0, 30)) } } } }
    function rename(r) { win.ask({ title: qsTr("Ebene umbenennen"), input: r.name, yes: qsTr("Umbenennen"), f: n => board.setLayerProp(r.id, "name", n) }) }
    function layerMenu(r, at) {
        win.menu(at, [{ n: qsTr("Umbenennen …"), g: "select", f: () => rename(r) }, { n: qsTr("Nach oben"), g: "up", f: () => board.moveLayer(r.id, -1) }, { n: qsTr("Nach unten"), g: "down", f: () => board.moveLayer(r.id, 1) }, r.kind === "fog" ? { n: r.room ? qsTr("Raum wieder verdecken") : qsTr("Alles zu"), g: "hide", f: () => board.fogFill(r.id, true) } : null, r.kind === "fog" ? { n: qsTr("Ganz aufdecken"), g: "reveal", f: () => board.fogFill(r.id, false) } : null, { sep: true }, { n: qsTr("Ebene löschen"), g: "trash", danger: true, f: () => board.removeLayer(r.id) }].filter(x => x))
    }
    Rectangle { id: rule; anchors { top: layers.bottom; topMargin: 8 } width: parent.width; height: 1; color: Theme.colorBorder }
    function type(d) { insp.type(d) }
    Inspector { id: insp; anchors { top: rule.bottom; topMargin: 8; left: parent.left; right: parent.right; bottom: parent.bottom } }
}
