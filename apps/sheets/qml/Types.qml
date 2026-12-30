import QtQuick
import "Model.js" as M
Chips {
    id: b
    readonly property var list: { Doc.srev; return Doc.open && M.at(path) || [] }
    Repeater { model: b.list; Chip { required property var modelData; required property int index; text: modelData; tone: "#c4644d"; strength: 0.34; onClose: M.drop(b.path, index) } }
    Btn { small: true; implicitHeight: 22; text: "+ damage type"
        onHit: Doc.top.pick(this, { search: true, keep: true, items: () => M.TY.map(n => ({ n: n, on: b.list.indexOf(n) >= 0, s: b.list.indexOf(n) >= 0 ? "✓" : "" })),
            cb: x => M.ch(() => { if (!M.at(b.path)) M.setp(b.path, []); const a = M.at(b.path), i = a.indexOf(x.n); if (i < 0) a.push(x.n); else a.splice(i, 1) }) }) }
}
