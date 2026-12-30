// Zustände und Folgen: „Prone on fail“, „Push 10 ft“, „Half damage on success“ oder eigene Worte
import QtQuick
import "Model.js" as M
Chips {
    id: b
    readonly property var list: { Doc.srev; return Doc.open && M.at(path) || [] }
    busy: inp.input.activeFocus
    function hint() { const a = M.fxHits(inp.text).map(n => ({ n: n, s: M.FXS[n] || (M.FX.indexOf(n) < 0 ? "your own" : "") })); if (a.length) Doc.top.hint(b, a, r => add({ n: r.n, d: M.far(r.n) ? "5" : "", w: "" }, true)); else Doc.top.closePop() }
    function add(x, ask) { inp.text = ""; Doc.top.closePop(); M.push(path, x); if (ask && !x.w) Qt.callLater(() => edit(list.length - 1)); else inp.input.forceActiveFocus() }
    function edit(i) { const c = rep.itemAt(i); if (c) Doc.top.effectMenu(c, path, i) }
    Repeater { id: rep; model: b.list; Chip { required property var modelData; required property int index; text: M.fxT(modelData); tone: "#ffbe5c"; strength: 0.2; clickable: true; onHit: b.edit(index); onClose: M.drop(b.path, index) } }
    Bare {
        id: inp
        placeholder: "Prone on fail, half damage …"; room: b.width - 20
        onChanged: b.hint()
        onCame: b.hint()
        onEnter: { const r = M.fxFrom(text); if (r) b.add(r.x, r.ask) }
        onBack: if (b.list.length) M.drop(b.path, b.list.length - 1)
        onGone: if (text.trim()) { const x = M.parseFx(text); text = ""; if (x) M.push(b.path, x) }
    }
}
