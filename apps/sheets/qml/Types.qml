// Schadensarten; ein Klick auf eine wechselt zwischen magical und nonmagical
import QtQuick
import "Model.js" as M
Chips {
    id: b
    readonly property string own: path.slice(0, -6) // Attacke, Zauber oder Folgeaktion, der die Liste gehört
    readonly property var list: { Doc.srev; return Doc.open && M.at(path) || [] }
    Repeater { model: b.list; Chip { required property var modelData; text: { Doc.rev; return modelData + (M.isMag(b.own, modelData) ? " · magical" : " · nonmagical") } tone: "#c4644d"; strength: 0.34; clickable: true; onHit: M.magToggle(b.own, modelData); onClose: M.typeToggle(b.own, modelData) } }
    Btn { small: true; implicitHeight: 22; text: "+ damage type"
        onHit: Doc.top.pick(this, { search: true, keep: true, items: () => M.TY.map(n => ({ n: n, on: b.list.indexOf(n) >= 0, s: b.list.indexOf(n) >= 0 ? "✓" : "" })), cb: x => M.typeToggle(b.own, x.n) }) }
}
