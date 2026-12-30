import QtQuick
import Nocta.Design
import Nocta.Sheets
import "Model.js" as M
Scroller {
    id: v
    readonly property var list: { Doc.srev; return M.camps.map(c => c.id) }
    property var found: []
    contentHeight: col.y + col.implicitHeight + 30
    Component.onCompleted: if (!list.length) found = store.found()
    Column {
        id: col
        width: Math.min(1200, v.width) - 48; x: (v.width - width) / 2; y: 30; spacing: 24
        Column { visible: !v.list.length; width: parent.width; spacing: 10
            Txt { text: "No campaign yet. Create one and start rolling."; font.pixelSize: 15; color: Theme.colorTextSecondary }
            Txt { visible: v.found.length > 0; topPadding: 14; text: "Campaign files in your downloads. Click one to bring everything over:"; color: Theme.colorTextSecondary; width: parent.width; wrapMode: Text.Wrap }
            Repeater { model: v.found; Btn { required property var modelData; text: modelData.name + ".dnd  ·  " + Qt.formatDateTime(modelData.when, "dd MMM, HH:mm"); onHit: Doc.top.importFile(modelData.path) } }
            Txt { visible: !v.found.length; topPadding: 6; color: Theme.colorTextTertiary; width: parent.width; wrapMode: Text.Wrap; text: "Coming from the browser version? Use “Export .dnd” there, then “Open .dnd file” here. Sheet, links, notes and pictures come along." } }
        Grid {
            id: g; width: parent.width; spacing: 18; columns: Math.max(1, Math.floor((width + 18) / 268)); readonly property real cw: (width - (columns - 1) * 18) / columns
            Repeater { model: KeyModel { keys: v.list } Item {
                id: card
                required property string key
                readonly property var c: { Doc.srev; return M.camps.find(c => c.id === key) || ({ name: "", cover: "" }) }
                width: Math.min(360, g.cw); height: 206
                transform: Translate { y: hh.hovered ? -5 : 0; Behavior on y { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.OutCubic } } }
                HoverHandler { id: hh }
                GlassCard { x: -pad; y: -pad; width: parent.width + 2 * pad; height: parent.height + 2 * pad }
                Item { width: parent.width; height: 150
                    Rectangle { anchors { fill: parent; margins: 1 } radius: 17; gradient: Gradient { orientation: Gradient.Horizontal; GradientStop { position: 0; color: "#2a9d8f" } GradientStop { position: 1; color: "#c4644d" } } visible: img.status !== Image.Ready
                        Txt { anchors.centerIn: parent; text: (card.c.name || "?")[0].toUpperCase(); font { pixelSize: 46; weight: Font.Bold } color: "#8cffffff" } }
                    RoundImage { id: img; anchors { fill: parent; margins: 1 } source: { Doc.srev; return Doc.pic(card.c.cover) } } }
                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: Doc.top.openCamp(card.key) }
                Accessible.role: Accessible.Button; Accessible.name: "Open " + card.c.name
                Accessible.onPressAction: Doc.top.openCamp(card.key)
                Row { x: 10; y: 160; width: parent.width - 20; spacing: 4
                    Plain { id: nm; width: parent.width - 84; size: 15; bold: true; bare: true; placeholder: "Campaign name"; Component.onCompleted: text = card.c.name; onEdited: { card.c.name = text; Doc.saveOther(card.c) } onEnter: Doc.top.openCamp(card.key) }
                    Icon { name: "image"; tip: "Choose cover image"; anchors.verticalCenter: nm.verticalCenter; onHit: Doc.top.choose("cover:" + card.key) }
                    Icon { name: "save"; tip: "Save as .dnd file"; anchors.verticalCenter: nm.verticalCenter; onHit: Doc.top.exportCamp(card.key) }
                    Icon { name: "x"; danger: true; tip: "Delete campaign"; anchors.verticalCenter: nm.verticalCenter; onHit: Doc.top.ask({ title: "Delete “" + card.c.name + "”?", text: "The sheet and all notes of this campaign go away. A copy stays in the folder “alt” next to your data.", yes: "Delete", cb: () => { store.remove(card.key); M.forget(card.key) } }) } }
            } }
        }
    }
}
