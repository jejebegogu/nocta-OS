// Bausteine für Angriff und Schaden: Zahlen, Würfel, Werte des Charakters; „1d10 lvl 5“ und „+1d8 each lvl“ gehen auch
import QtQuick
import Nocta.Design
import "Model.js" as M
Chips {
    id: b
    property string placeholder
    property bool showTotal: true
    readonly property var parts: { Doc.rev; return Doc.open && M.at(path) || [] }
    readonly property var alive: { Doc.rev; return Doc.open && parts.length ? M.live(parts, M.own(path)) : [] }
    total: { Doc.rev; return showTotal && Doc.open && M.own(path) ? M.tot(path) : "" }
    why: () => M.whyTot(path)
    busy: inp.input.activeFocus
    function hint() { const a = M.tokHints(inp.text); if (a.length) Doc.top.hint(b, a, r => add(r.t)); else Doc.top.closePop() }
    function add(x) { inp.text = ""; M.push(path, x); inp.input.forceActiveFocus(); Qt.callLater(hint) }
    function commit() { const x = M.parseTok(inp.text.replace(/\+\s*$/, "")); if (x) add(x); return !!x }
    Repeater { model: b.parts.length
        Chip { required property int index; readonly property var p: b.parts[index] || ({ k: "flat", v: "" }); text: { Doc.rev; return M.pn(p) } off: b.alive.indexOf(b.parts[index]) < 0; onClose: M.drop(b.path, index); HoverHandler { id: ph } Why { on: ph.hovered; what: () => { const x = M.whyPart(parent.p, M.scale(b.parts, M.own(b.path)).more); return { t: x.n, v: x.v, rows: [], note: x.s } } } } }
    Bare {
        id: inp
        placeholder: b.placeholder; room: b.width - 90
        onChanged: if (!/\+\s*$/.test(text) || !b.commit()) b.hint()
        onCame: b.hint()
        onEnter: if (!b.commit()) Doc.top.hintTake()
        onBack: if (b.parts.length) M.drop(b.path, b.parts.length - 1)
        onGone: if (text) { const x = M.parseTok(text); if (x) { text = ""; M.push(b.path, x) } }
    }
}
