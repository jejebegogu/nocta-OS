import QtQuick
import Nocta.Design
import "Model.js" as M
Entry {
    id: c
    readonly property bool open: { Doc.srev; return !!e.open }
    readonly property bool conc: { Doc.srev; return !!e.conc }
    Name {
        width: parent.width; path: c.path; open: c.open; placeholder: "Spell name"
        Marks { node: c.key; anchors.verticalCenter: parent.verticalCenter }
        Btn { small: true; text: "Use"; dot: { Doc.rev; return c.e.gone ? "" : M.costOf(c.e) } onHit: M.useSpell(c.path, this) }
    }
    Txt { visible: !c.open && text !== ""; x: 28; width: parent.width - 28; wrapMode: Text.Wrap; font.pixelSize: 12; color: Theme.colorTextSecondary; text: { Doc.rev; return c.e.gone ? "" : M.spellInfo(c.path) } HoverHandler { id: h1 } Why { on: h1.hovered; what: () => M.whyTot(c.path + ".bonus") || M.whyTot(c.path + ".dmg") } }
    Flow {
        id: chips
        visible: !c.open && !c.e.gone && (!!c.e.prep || c.conc || c.e.types.length > 0 || !!c.e.fol); x: 28; width: parent.width - 28; spacing: 5
        Chip { visible: { Doc.srev; return !!c.e.prep } text: "Prepared"; closable: false }
        Chip { visible: c.conc; text: "Concentration"; closable: false }
        Repeater { model: { Doc.srev; return c.open ? [] : c.e.types } Chip { required property string modelData; text: { Doc.rev; return M.tyName(c.path, modelData) } tone: "#c4644d"; strength: 0.34; closable: false } }
        Chip { visible: { Doc.srev; return !!c.e.fol } closable: false; dot: { Doc.srev; return c.e.fol ? c.e.fol.k : "" } off: { Doc.srev; return !(c.e.fol && c.e.fol.up) } text: { Doc.rev; return c.e.fol ? M.folName(c.e) : "" } }
    }
    Situ { x: 28; width: parent.width - 28; path: c.path; pills: true; visible: !c.open && count > 0 }
    Loader { width: parent.width; active: c.open; visible: active; sourceComponent: Column { spacing: 7
        Item { width: parent.width; height: 26
            Row { spacing: 8
                Btn { visible: c.list === "spells"; small: true; text: "Prepared"; kind: { Doc.srev; return c.e.prep ? "primary" : "" } onHit: M.toggle(c.path + ".prep") }
                Btn { small: true; text: "Concentration"; kind: c.conc ? "primary" : ""; onHit: M.toggle(c.path + ".conc") } }
            Row { anchors.right: parent.right; spacing: 3
                Icon { name: "link"; tip: "Add a link: website or another entry"; onHit: Doc.top.linkMenu(c.key, c) }
                Icon { name: "x"; danger: true; tip: "Delete"; onHit: M.remove(c.list, c.key) } } }
        Grid {
            id: g
            width: parent.width; columns: width > 270 ? 2 : 1; spacing: 7
            readonly property real cw: (width - (columns - 1) * 7) / columns
            Field { width: g.cw; label: "Casting time"; path: c.path + ".time"; placeholder: "1 action"; hints: q => M.typeHints(path, q).map(n => ({ n: n })) }
            Field { width: g.cw; label: "Range"; path: c.path + ".range"; placeholder: "60 feet"; hints: q => M.typeHints(path, q).map(n => ({ n: n })) }
            Field { width: g.cw; label: c.conc ? "Duration · Concentration" : "Duration"; path: c.path + ".dur"; placeholder: c.conc ? "up to 1 minute" : "Instantaneous"; hints: q => M.typeHints(path, q).map(n => ({ n: n })) }
            Labeled { width: g.cw; label: "Components"
                Item { width: parent.width; height: 30
                    HoverHandler { id: vh }
                    Row { anchors.verticalCenter: parent.verticalCenter; spacing: 4
                        Repeater { model: [["cv", "V", "Verbal"], ["cs", "S", "Somatic"], ["cm", "M", "Material"]]; Tag { required property var modelData; text: modelData[1]; tip: modelData[2]; on: { Doc.srev; return !!c.e[modelData[0]] } onHit: M.toggle(c.path + "." + modelData[0]) } } }
                    Node { node: "f:" + c.key + ".vsm"; near: vh.hovered; linkable: false } } }
        }
        Field { visible: { Doc.srev; return !!c.e.cm || !!c.e.mat } width: parent.width; label: "Material"; path: c.path + ".mat"; placeholder: "Material" }
        RollBox { width: parent.width; path: c.path }
        Labeled { width: parent.width; label: "Damage / healing"; Toks { width: parent.width; path: c.path + ".dmg"; placeholder: c.list === "cantrips" ? "1d10 lvl 1, then Enter" : "8d6, +1d6 each lvl" } }
        Situ { width: parent.width; path: c.path }
        Labeled { width: parent.width; label: "Damage type"; Types { width: parent.width; path: c.path + ".types" } }
        Labeled { width: parent.width; label: "Effects"; Effects { width: parent.width; path: c.path + ".fx" } }
        FollowUp { width: parent.width; path: c.path }
        Area { width: parent.width; path: c.path + ".txt"; placeholder: "Notes: range, components, effect" } } }
}
