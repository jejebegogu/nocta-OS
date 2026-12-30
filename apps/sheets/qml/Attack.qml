import QtQuick
import Nocta.Design
import "Model.js" as M
Entry {
    id: c
    readonly property bool open: { Doc.srev; return !!e.open }
    readonly property bool lengthy: { Doc.srev; return e.roll === "both" || e.roll === "save" || !!e.when && Object.keys(e.when).length > 0 } // zu lang für die Kopfzeile
    Name {
        width: parent.width; path: c.path; open: c.open; placeholder: "Attack name"
        // Beim Anklicken: vorhandene Einträge zum Übernehmen
        field.hints: q => M.attackFrom(c.key).filter(x => !q || x.n.toLowerCase().indexOf(q.toLowerCase()) >= 0)
        field.pathPick: false
        field.onPick: x => { Doc.top.closePop(); M.takeAttack(c.key, x) }
        Txt { visible: !c.open && !c.lengthy && text !== ""; text: { Doc.rev; return c.e.gone ? "" : M.hit(c.path) } font.weight: Font.Bold; color: Theme.colorAccent; leftPadding: 6; rightPadding: 6; anchors.verticalCenter: parent.verticalCenter; HoverHandler { id: h1 } Why { on: h1.hovered; what: () => M.whyTot(c.path + ".bonus") } }
        Marks { node: c.key; anchors.verticalCenter: parent.verticalCenter }
        UseBtn { path: c.path; list: c.list }
        Icon { name: "up"; size: 22; tip: "Move up"; onHit: M.moveUp(c.list, c.key) }
        Icon { name: "link"; size: 22; tip: "Add a link: website or another entry"; onHit: Doc.top.linkMenu(c.key, c) }
        Icon { name: "x"; size: 22; danger: true; tip: "Delete"; onHit: M.remove(c.list, c.key) }
    }
    Chip { readonly property var sp: { Doc.srev; return Doc.open && !c.e.gone ? M.spellOf(c.e) : null } visible: !!sp; x: 28; closable: false; text: { Doc.rev; return M.spellLvl(sp) } }
    Txt { visible: !c.open && text !== ""; x: 28; width: parent.width - 28; wrapMode: Text.Wrap; font.pixelSize: 12; color: Theme.colorTextSecondary; text: { Doc.rev; return c.e.gone ? "" : [c.lengthy ? M.hit(c.path) : "", M.tot(c.path + ".dmg").replace("= ", "") && [M.tot(c.path + ".dmg").replace("= ", "")].concat(M.tyNames(c.path)).join(" ")].concat(c.e.range || "", c.e.fx.map(M.fxT)).filter(Boolean).join(" · ") } HoverHandler { id: h2 } Why { on: h2.hovered; what: () => M.whyTot(c.path + ".dmg") } }
    Situ { x: 28; width: parent.width - 28; path: c.path; pills: true; visible: !c.open && count > 0 }
    Loader { width: parent.width; active: c.open; visible: active; sourceComponent: Column { spacing: 7
        Labeled { width: parent.width; label: "Costs"; Costs { width: parent.width; path: c.path + ".act"; current: { Doc.srev; return c.e.gone ? "" : M.costOf(c.e, c.list) } } }
        Field { width: parent.width; label: "Range"; path: c.path + ".range"; placeholder: "5 ft, or 80/320 ft"; hints: q => M.typeHints(path, q).map(n => ({ n: n })) }
        RollBox { width: parent.width; path: c.path }
        Labeled { width: parent.width; label: "Damage"; Toks { width: parent.width; path: c.path + ".dmg"; placeholder: "1d8+ …" } }
        Situ { width: parent.width; path: c.path }
        Labeled { width: parent.width; label: "Damage type"; Types { width: parent.width; path: c.path + ".types" } }
        Labeled { width: parent.width; label: "Effects"; Effects { width: parent.width; path: c.path + ".fx" } }
        FollowUp { width: parent.width; path: c.path }
        Area { width: parent.width; path: c.path + ".txt"; placeholder: "Effect, range, notes" } } }
}
