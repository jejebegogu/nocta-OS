// Suche im gezeigten Bogen oder in der Notiz (Strg+F) wie im Browser: alle Treffer gelb, der aktuelle orange, dazu Zähler, vor und zurück.
// Durchsucht wird, was auf der Seite steht; zugeklappte Einträge mit einem Treffer im Text gehen auf, sobald man dort ankommt
import QtQuick
import Nocta.Design
import Nocta.Sheets
import "Model.js" as M
Item {
    id: f
    property var hits: []          // {it, a, n} im Element it ab Zeichen a, oder {id} für einen zugeklappten Eintrag
    property int at: -1
    property alias text: box.text
    property var marks: []
    readonly property string q: box.text.toLowerCase()
    readonly property var flick: !Doc.page ? null : Doc.page.isSheet ? Doc.page.flick : Doc.page
    readonly property int most: 500
    property string into           // eben aufgeklappter Eintrag, in dem es weitergeht
    visible: false
    width: 340; height: 44
    function show() { visible = true; box.focusIt(); scan(true) }
    function hide() { if (!visible) return; visible = false; clear(); hits = []; at = -1; parent.forceActiveFocus() }
    function clear() { for (const m of marks) if (m) m.destroy(); marks = [] }

    function texts(it, out) {
        if (!it.visible || it.opacity === 0 || it.objectName === "ph" || it.objectName === "mark") return
        if (it.positionToRectangle !== undefined || it.paintedWidth !== undefined && it.text !== undefined) out.push(it)
        const a = []
        for (let i = 0; i < it.children.length; i++) a.push(it.children[i])
        // Lesereihenfolge; sort in Qt ist nicht stabil
        a.map((c, i) => [c, i]).sort((x, y) => Math.round(x[0].y - y[0].y) || Math.round(x[0].x - y[0].x) || x[1] - y[1]).forEach(c => texts(c[0], out))
    }
    function rich(it) { return it.positionToRectangle === undefined && it.textFormat !== Text.PlainText }
    // Für gezeichneten Text rechnet ein unsichtbares Textfeld mit denselben Maßen aus, wo ein Zeichen steht
    TextEdit { id: probe; visible: false; readOnly: true }
    function measure(it) {
        probe.textFormat = rich(it) ? TextEdit.RichText : TextEdit.PlainText
        probe.baseUrl = "file:///"
        probe.font = it.font; probe.wrapMode = it.wrapMode; probe.horizontalAlignment = it.horizontalAlignment
        probe.width = Math.max(1, it.width - it.leftPadding - it.rightPadding); probe.text = it.text
        return probe.getText(0, probe.length)
    }
    function rects(h) {
        const it = h.it, edit = it.positionToRectangle !== undefined, out = []
        if (!edit) measure(it)
        const src = edit ? it : probe, dx = edit ? 0 : it.leftPadding, k = edit ? 1 : rich(it) ? 1 : it.lineHeight
        const free = edit ? 0 : it.height - it.topPadding - it.bottomPadding - it.contentHeight
        const dy = edit ? 0 : it.topPadding + (it.verticalAlignment === Text.AlignVCenter ? free / 2 : it.verticalAlignment === Text.AlignBottom ? free : 0)
        for (let i = h.a; i < h.a + h.n; i++) {
            const r = src.positionToRectangle(i), e = src.positionToRectangle(i + 1), last = out[out.length - 1]
            const right = Math.abs(e.y - r.y) < 1 ? e.x : r.x + 6
            if (last && Math.abs(last.ry - r.y) < 1) { last.w = right - (last.x - dx); last.n++ }
            else out.push({ x: r.x + dx, y: r.y * k + dy, ry: r.y, w: right - r.x, h: r.height, a: i, n: 1 })
        }
        const all = edit ? it.text : probe.getText(0, probe.length)
        return out.map(r => ({ x: r.x, y: r.y, w: r.w, h: r.h, t: rich(it) ? "" : all.substr(r.a, r.n) }))
    }
    Component { id: markC; Rectangle {
        property bool now
        property string t
        property var of
        objectName: "mark"; radius: 2; z: t ? 1 : -1; color: now ? "#ff9632" : "#ffe03d"; opacity: t ? 1 : now ? 0.75 : 0.4
        Text { objectName: "ph"; visible: parent.t !== ""; height: parent.height; text: parent.t; textFormat: Text.PlainText; color: "#10181d"; verticalAlignment: Text.AlignVCenter; Component.onCompleted: font = parent.of.font } } }

    function scan(fresh) {
        if (!visible) return
        const old = hits[at], y0 = fresh ? (old && !old.id ? posOf(old) : flick ? flick.contentY : 0) : -1
        clear()
        const out = [], q = f.q, w = q.length
        if (w && flick) {
            const list = []; texts(flick.contentItem, list)
            for (const it of list) {
                if (out.length >= most) break
                const t = (rich(it) ? measure(it) : String(it.text)).toLowerCase()
                for (let i = t.indexOf(q); i >= 0 && out.length < most; i = t.indexOf(q, i + w)) out.push({ it: it, a: i, n: w })
            }
            if (Doc.page.isSheet) folded(q, out)
        }
        const same = old ? out.findIndex(h => old.id ? h.id === old.id : h.it === old.it && h.a === old.a) : -1
        hits = out
        if (into) { const e = Doc.items[into]; into = ""; const i = e ? out.findIndex(h => h.it && has(e.parent, h.it)) : -1; if (i >= 0) { draw(i, true); return } }
        if (!out.length) { at = -1; return }
        if (fresh) { const i = out.findIndex(h => posOf(h) >= y0 - 1); draw(i < 0 ? 0 : i, true) }
        else draw(same >= 0 ? same : Math.max(0, Math.min(at, out.length - 1)), false)
    }
    function has(a, b) { while (b) { if (b === a) return true; b = b.parent } return false }
    // Zugeklappte Einträge, deren Text passt und von denen sonst nichts gefunden ist, der Höhe nach einsortiert
    function folded(q, out) {
        const s = M.S()
        for (const l of M.LK) for (const e of s[l[0]]) {
            const it = Doc.items[e.id]
            if (M.isOpen(e) || !e.txt || e.txt.toLowerCase().indexOf(q) < 0 || !it || !it.visible || out.some(h => h.it && has(it.parent, h.it))) continue
            const x = { id: e.id }, p = it.mapToItem(flick.contentItem, 0, 0), i = out.findIndex(h => { const o = h.it || Doc.items[h.id], b = o.mapToItem(flick.contentItem, 0, 0); return b.y > p.y && Math.abs(b.x - p.x) < it.width })
            if (i < 0) out.push(x); else out.splice(i, 0, x)
        }
    }
    function posOf(h) { const it = h.it || Doc.items[h.id]; return it ? it.mapToItem(flick.contentItem, 0, h.it ? rects(h)[0].y : 0).y : 0 }
    function draw(i, go) {
        clear(); at = i
        const m = []
        hits.forEach((h, n) => { if (h.it) for (const r of rects(h)) { const o = markC.createObject(f, { now: n === i, t: r.t, of: h.it, x: r.x, y: r.y, width: r.w, height: r.h }); o.parent = h.it; m.push(o) } })
        marks = m
        if (!go) return
        const h = hits[i], y = posOf(h)
        if (h.id) { into = h.id; M.quiet(() => M.byId(h.id).open = true); later.restart(); return }
        if (y < flick.contentY + 80 || y > flick.contentY + flick.height - 110) flick.to(y - flick.height * 0.4)
    }
    function step(d) { if (hits.length) draw((at + d + hits.length) % hits.length, true) }
    Timer { id: later; interval: 90; onTriggered: f.scan(false) }
    Timer { id: typed; interval: 60; onTriggered: f.scan(true) }
    Connections { target: Doc; enabled: f.visible
        function onRevChanged() { later.restart() }
        function onSrevChanged() { later.restart() }
        function onPageChanged() { f.clear(); f.hits = []; f.at = -1; typed.restart() } }
    Connections { target: f.flick; enabled: f.visible; function onWidthChanged() { later.restart() } }

    GlassCard { x: -pad; y: -pad; width: f.width + 2 * pad; height: f.height + 2 * pad; radius: 14; tint: "#fa22313c"; shine: 0.35 }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; hoverEnabled: true; onWheel: e => e.accepted = true }
    Row {
        anchors { fill: parent; leftMargin: 7; rightMargin: 8 } spacing: 4
        Plain { id: box; width: parent.width - 60 - 3 * 28 - 16; anchors.verticalCenter: parent.verticalCenter; placeholder: "Find in this page"
            onEdited: typed.restart()
            onEnter: (ctrl, shift) => f.step(shift ? -1 : 1)
            onEsc: f.hide()
            onMove: d => f.step(d) }
        Txt { objectName: "findCount"; width: 60; height: parent.height; horizontalAlignment: Text.AlignHCenter; font.pixelSize: 12; color: f.q && !f.hits.length ? Theme.colorDanger : Theme.colorTextSecondary; text: !f.q ? "" : f.hits.length ? (f.at + 1) + "/" + f.hits.length + (f.hits.length >= f.most ? "+" : "") : "0/0" }
        Icon { size: 28; name: "prev"; tip: "Previous (Shift+Enter)"; anchors.verticalCenter: parent.verticalCenter; onHit: f.step(-1) }
        Icon { size: 28; name: "next"; tip: "Next (Enter)"; anchors.verticalCenter: parent.verticalCenter; onHit: f.step(1) }
        Icon { size: 28; name: "x"; tip: "Close (Esc)"; anchors.verticalCenter: parent.verticalCenter; onHit: f.hide() }
    }
}
