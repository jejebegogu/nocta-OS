import QtQuick
import Nocta.Design
import "Model.js" as M
Entry {
    id: c
    readonly property bool open: { Doc.srev; return !!e.open }
    Name {
        width: parent.width; path: c.path; open: c.open; placeholder: "Attack name"
        // Beim Anklicken: vorhandene Einträge zum Übernehmen
        field.hints: q => M.attackFrom(c.key).filter(x => !q || x.n.toLowerCase().indexOf(q.toLowerCase()) >= 0)
        field.pathPick: false
        field.onPick: x => { Doc.top.closePop(); M.takeAttack(c.key, x) }
        Txt { visible: !c.open && text !== ""; text: { Doc.rev; return c.e.gone ? "" : M.hit(c.path) } font.weight: Font.Bold; color: Theme.colorAccent; leftPadding: 6; rightPadding: 6; anchors.verticalCenter: parent.verticalCenter }
        Marks { node: c.key; anchors.verticalCenter: parent.verticalCenter }
        UseBtn { path: c.path; list: c.list }
        Icon { name: "up"; size: 22; tip: "Move up"; onHit: M.moveUp(c.list, c.key) }
        Icon { name: "link"; size: 22; tip: "Add a link: website or another entry"; onHit: Doc.top.linkMenu(c.key, c) }
        Icon { name: "x"; size: 22; danger: true; tip: "Delete"; onHit: M.remove(c.list, c.key) }
    }
    Txt { visible: !c.open && text !== ""; x: 28; width: parent.width - 28; wrapMode: Text.Wrap; font.pixelSize: 12; color: Theme.colorTextSecondary; text: { Doc.rev; return c.e.gone ? "" : [M.tot(c.path + ".dmg").replace("= ", "") && [M.tot(c.path + ".dmg").replace("= ", "")].concat(c.e.types).join(" ")].concat(c.e.fx.map(M.fxT)).filter(Boolean).join(" · ") } }
    Loader { width: parent.width; active: c.open; visible: active; sourceComponent: Column { spacing: 7
        Labeled { width: parent.width; label: "Costs"; Costs { width: parent.width; path: c.path + ".act"; current: { Doc.srev; return c.e.gone ? "" : M.costOf(c.e, c.list) } } }
        RollBox { width: parent.width; path: c.path }
        Labeled { width: parent.width; label: "Damage"; Toks { width: parent.width; path: c.path + ".dmg"; placeholder: "1d8+ …" } }
        Labeled { width: parent.width; label: "Damage type"; Types { width: parent.width; path: c.path + ".types" } }
        Labeled { width: parent.width; label: "Effects"; Effects { width: parent.width; path: c.path + ".fx" } }
        FollowUp { width: parent.width; path: c.path }
        Area { width: parent.width; path: c.path + ".txt"; placeholder: "Effect, range, notes" } } }
}
