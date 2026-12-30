// Folgeaktion eines Eintrags, solange er läuft (Heat Metal: jede Runde als Bonus action noch einmal Schaden)
import QtQuick
import Nocta.Design
import "Model.js" as M
Column {
    id: c
    property string path
    readonly property var e: Doc.e(path)
    readonly property var f: { Doc.srev; return e.fol || null }
    spacing: 3
    Tag { visible: !c.f; text: "+ follow-up action"; tip: "Something you can do again while this runs, like Heat Metal"; onHit: M.folAdd(c.path) }
    Loader {
        width: c.width; active: !!c.f; visible: active
        sourceComponent: Labeled {
            label: "Follow-up action while it runs"
            Item {
                width: parent.width; implicitHeight: box.implicitHeight + 16
                Dashes { anchors.fill: parent; radius: 11; color: "#3dffffff" }
                Column {
                    id: box; x: 8; y: 8; width: parent.width - 16; spacing: 7
                    Row { width: parent.width; spacing: 4
                        Field { width: parent.width - 28; path: c.path + ".fol.name"; placeholder: { Doc.rev; return (c.e.name || "Entry") + " again" } }
                        Icon { name: "x"; danger: true; tip: "Remove the follow-up action"; anchors.verticalCenter: parent.verticalCenter; onHit: M.folRemove(c.path) } }
                    Row { width: parent.width; spacing: 6
                        Switch { id: sw; on: { Doc.srev; return !!c.f && c.f.up } onHit: M.folToggle(c.path); anchors.verticalCenter: parent.verticalCenter }
                        Txt { width: parent.width - sw.width - ub.width - 12; text: c.e.conc ? "while you concentrate on it" : "on with Use, off by hand"; font.pixelSize: 12; color: Theme.colorTextTertiary; elide: Text.ElideRight; anchors.verticalCenter: parent.verticalCenter }
                        Btn { id: ub; small: true; text: "Use"; dot: { Doc.srev; return c.f ? c.f.k : "" } enabled: { Doc.srev; return !!c.f && c.f.up } onHit: M.folUse(c.path) } }
                    Costs { width: parent.width; path: c.path + ".fol.k"; current: { Doc.srev; return c.f ? c.f.k : "" } }
                    Toks { width: parent.width; path: c.path + ".fol.dmg"; placeholder: { Doc.srev; return c.e.dmg && c.e.dmg.length && c.f && !c.f.dmg.length ? "Same damage as above" : "1d8+ …" } }
                    Types { width: parent.width; visible: !c.e.types; path: c.path + ".fol.types" }
                    Row { visible: { Doc.srev; return M.bySlot(c.e) } width: parent.width
                        Txt { width: parent.width - 52; text: "Cast with slot level"; font.pixelSize: 12; color: Theme.colorTextSecondary; anchors.verticalCenter: parent.verticalCenter }
                        Field { width: 52; path: c.path + ".fol.l"; placeholder: { Doc.srev; return String(M.slotLvl(c.e)) } number: true } }
                }
            }
        }
    }
}
