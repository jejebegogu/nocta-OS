import QtQuick
import "Model.js" as M
Entry {
    id: c
    pad: 10
    Item { width: parent.width; height: Math.max(tags.implicitHeight, 24)
        Flow { id: tags; width: parent.width - tl.width - 6; spacing: 5; Repeater { model: ["Wild shape", "Steed", "Familiar", "Companion"]; Tag { required property string modelData; text: modelData; on: { Doc.srev; return c.e.type === modelData } onHit: M.put(c.path + ".type", modelData) } } }
        Row { id: tl; anchors.right: parent.right; spacing: 3
            Marks { node: c.key; anchors.verticalCenter: parent.verticalCenter }
            Icon { name: "link"; tip: "Add a link: website or another entry"; onHit: Doc.top.linkMenu(c.key, c) }
            Icon { name: "x"; danger: true; tip: "Delete"; onHit: M.remove(c.list, c.key) } } }
    Row { width: parent.width; spacing: 12
        Field { width: (parent.width - 12) / 2; path: c.path + ".name"; placeholder: "Name"; bold: true; noNode: true; dragName: true }
        Field { width: (parent.width - 12) / 2; path: c.path + ".species"; placeholder: "Species" } }
    Grid { id: g; width: parent.width; columns: 6; spacing: 6; Repeater { model: M.BEAST; Field { required property string modelData; width: (g.width - 30) / 6; label: modelData; path: c.path + "." + modelData; center: true } } }
    Grid { id: h; width: parent.width; columns: 2; spacing: 10; Repeater { model: M.BEASTTXT; Area { required property string modelData; width: (h.width - 10) / 2; label: modelData; path: c.path + "." + modelData } } }
}
