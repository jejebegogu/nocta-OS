// Gegenstände: Magic items, Potions, Components, Tools
import QtQuick
import "Model.js" as M
Entry {
    id: c
    Name {
        width: parent.width; path: c.path; foldable: false; placeholder: "Name"
        Marks { node: c.key; anchors.verticalCenter: parent.verticalCenter }
        UseBtn { visible: c.list === "potions"; path: c.path; list: c.list }
        Icon { name: "link"; size: 22; tip: "Add a link: website or another entry"; onHit: Doc.top.linkMenu(c.key, c) }
        Icon { name: "x"; size: 22; danger: true; tip: "Delete"; onHit: M.remove(c.list, c.key) }
    }
    Area { visible: c.list === "magic" || c.list === "potions"; width: parent.width; path: c.path + ".txt"; placeholder: "Details" }
    Labeled { visible: c.list === "potions"; width: parent.width; label: "Costs"; Costs { width: parent.width; path: c.path + ".act"; current: { Doc.srev; return c.e.gone ? "" : M.costOf(c.e, c.list) } } }
    Row {
        id: r
        width: parent.width; spacing: 8
        readonly property int n: 1 + (c.list === "potions" || c.list === "comps" ? 1 : 0) + (c.list !== "potions" ? 1 : 0)
        readonly property real cw: (width - (n - 1) * 8 - (at.visible ? at.width + 8 : 0)) / n
        Field { visible: c.list === "potions" || c.list === "comps"; width: r.cw; label: "Amount"; path: c.path + ".amount"; number: true }
        Field { width: r.cw; label: "Worth"; path: c.path + ".worth"; center: true }
        Field { visible: c.list !== "potions"; width: r.cw; label: "Weight"; path: c.path + ".weight"; center: true }
        Btn { id: at; visible: c.list === "magic"; small: true; text: "Attuned"; anchors.bottom: parent.bottom; anchors.bottomMargin: 3; kind: { Doc.srev; return c.e.att ? "primary" : "" } onHit: M.toggle(c.path + ".att") }
    }
}
