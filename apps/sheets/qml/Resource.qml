import QtQuick
import "Model.js" as M
Entry {
    id: c
    Name {
        width: parent.width; path: c.path; foldable: false; placeholder: "Name"
        Marks { node: c.key; anchors.verticalCenter: parent.verticalCenter }
        Txt { text: "Used"; font.pixelSize: 11; color: "#b4c6ca"; leftPadding: 6; anchors.verticalCenter: parent.verticalCenter }
        Counter { path: c.path + ".used"; anchors.verticalCenter: parent.verticalCenter; max: { Doc.rev; return c.e.max === undefined || c.e.max === "" ? "" : M.N(c.e.max) } }
        Txt { text: "Max"; font.pixelSize: 11; color: "#b4c6ca"; rightPadding: 3; anchors.verticalCenter: parent.verticalCenter }
        Field { width: 46; path: c.path + ".max"; number: true; anchors.verticalCenter: parent.verticalCenter }
        Icon { name: "link"; size: 22; tip: "Add a link: website or another entry"; anchors.verticalCenter: parent.verticalCenter; onHit: Doc.top.linkMenu(c.key, c) }
        Icon { name: "x"; size: 22; danger: true; tip: "Delete"; anchors.verticalCenter: parent.verticalCenter; onHit: M.remove(c.list, c.key) }
    }
}
