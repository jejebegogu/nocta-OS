// Aufklappliste: Auswahl mit Suche, Vorschläge beim Tippen, Rechtsklick-Menü, Links, Alignment
import QtQuick
import Nocta.Design
import Nocta.Sheets
import "Model.js" as M
Item {
    id: p
    property string mode            // "", "pick", "hint", "menu", "link", "effect", "align"
    property Item anchor
    property var o: ({})
    property var rows: []
    property int hi: -1
    property string node            // Link-Modus: worum es geht
    property string fxPath
    property int fxAt
    readonly property bool shown: mode !== ""
    visible: shown
    width: mode === "menu" ? Math.max(220, Math.min(360, widest + 24)) : 280
    property real widest: 0
    height: Math.min(mode === "link" ? 420 : 340, box.y + col.implicitHeight + 8)
    transformOrigin: Item.Top
    NumberAnimation on scale { id: pop; from: 0.94; to: 1; duration: Theme.durationNormal; easing.type: Easing.OutBack; running: false }
    NumberAnimation on opacity { id: fade; from: 0; to: 1; duration: Theme.durationFast; running: false }

    function close() {
        if (!shown) return
        mode = ""; anchor = null; hi = -1; rows = []; o = {}
        if (Doc.link) Doc.link = null
    }
    function begin(m, a, opt) {
        const again = shown && mode === m && anchor === a
        if (shown && !again) close()
        mode = m; anchor = a || null; o = opt || {}; hi = -1
        if (!again) { list.contentY = 0; search.text = ""; if (Theme.motionFactor > 0) { pop.restart(); fade.restart() } }
        redraw(); place()
        if (search.visible && !(m === "link" && node)) search.input.forceActiveFocus()
    }
    function redraw() {
        const q = search.visible ? search.text : ""
        const a = o.items ? o.items(q) : []
        rows = search.visible ? a.filter(x => x.n.toLowerCase().indexOf(q.trim().toLowerCase()) >= 0) : a
        if (hi >= rows.length) hi = -1
    }
    // Unter das Element, oder darüber, wenn unten kein Platz ist; im Link-Modus neben die Spalte
    function place(pt) {
        const W = parent.width, H = parent.height, h = height
        if (pt) { x = Math.max(8, Math.min(pt.x, W - width - 8)); y = Math.max(8, Math.min(pt.y, H - h - 8)); return }
        if (!anchor) return
        const a = anchor.mapToItem(parent, 0, 0), b = a.y + anchor.height
        if (mode === "link") {
            let c = anchor; while (c && !c.isColumn) c = c.parent
            const l = c ? c.mapToItem(parent, 0, 0).x : a.x, r = c ? l + c.width : a.x + anchor.width
            x = r + 12 + width < W ? r + 12 : l - 12 - width > 0 ? l - 12 - width : W - width - 12
            y = Math.max(60, Math.min(a.y - 30, H - h - 12)); return
        }
        x = Math.max(8, Math.min(a.x, W - width - 8))
        y = b + h + 8 > H && a.y > h + 8 ? a.y - h - 5 : Math.min(b + 5, H - h - 8)
    }
    onHeightChanged: if (mode !== "menu") place()
    function take(i, ctrl) {
        const r = rows[i]
        if (!r || r.off) return
        const cb = o.cb, keep = o.keep
        if (!keep) close()
        if (r.f) r.f(); else cb(r)
        if (keep && shown) { if (mode === "link" && !ctrl) close(); else redraw() }
    }
    function step(d) {
        if (!rows.length) return false
        let i = hi; for (let n = 0; n < rows.length; n++) { i = (i + d + rows.length) % rows.length; if (!rows[i].off) break }
        hi = i; list.see(i * 31); return true
    }
    Connections { target: Doc; function onSrevChanged() { if (p.shown && p.o.keep) Qt.callLater(() => { if (p.shown) p.redraw() }) } }
    TextMetrics { id: tm; font { family: Theme.fontFamily; pixelSize: 13 } }
    onRowsChanged: if (mode === "menu") { let w = 0; for (const r of rows) { tm.text = r.n + (r.s ? "      " + r.s : ""); w = Math.max(w, tm.advanceWidth) } widest = w }

    GlassCard { x: -pad; y: -pad; width: p.width + 2 * pad; height: p.height + 2 * pad; radius: 14; tint: "#fa22313c"; shine: 0.35 }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; hoverEnabled: true; onWheel: e => e.accepted = true }
    Item {
        id: box; x: 7; y: 7; width: p.width - 14; height: p.height - 14; clip: true
        Scroller {
            id: list; anchors.fill: parent; contentHeight: col.implicitHeight + 1
            Column {
                id: col; width: list.width
                Loader { width: parent.width; active: p.mode === "link" && p.node !== ""; visible: active; sourceComponent: Column {
                    spacing: 5; bottomPadding: 8
                    Row { spacing: 6; leftPadding: 3; height: 22; Glyph { name: "web"; color: Theme.colorAccent; anchors.verticalCenter: parent.verticalCenter } Txt { text: "Website"; font.weight: Font.DemiBold; height: 22 } }
                    Plain { id: webf; width: parent.width; placeholder: "Paste a link, e.g. patreon.com/…"; Component.onCompleted: { text = M.getWeb(p.node); focusIt() } onEdited: M.setWeb(p.node, text); onEnter: p.close(); onEsc: p.close() }
                } }
                Item { width: parent.width; height: visible ? 44 : 0; visible: p.mode === "link"
                    Glyph { id: lg; name: "link"; color: Theme.colorAccent; x: 3; y: 2 }
                    Txt { x: 24; width: parent.width - 80; text: p.node ? "Click anything in the sheet, or here" : "Click an entry in the sheet, or here"; font.weight: Font.DemiBold; font.pixelSize: 12; elide: Text.ElideRight }
                    Txt { x: 24; y: 19; text: "Ctrl + click picks several"; font.pixelSize: 11; color: Theme.colorTextTertiary }
                    Btn { anchors.right: parent.right; small: true; text: "Done"; onHit: p.close() } }
                Plain { id: search; visible: p.mode === "link" || p.mode === "pick" && !!p.o.search; width: parent.width; placeholder: p.o.placeholder || "Search…"; onEdited: { p.hi = -1; p.redraw() } onEsc: p.close(); onMove: d => p.step(d)
                    onEnter: c => p.take(p.hi >= 0 ? p.hi : p.rows.findIndex(r => !r.off), c) }
                Item { width: 1; height: search.visible ? 5 : 0 }
                Loader { width: parent.width; active: p.mode === "effect"; visible: active; sourceComponent: Column {
                    id: fx
                    readonly property var it: { Doc.srev; return (M.at(p.fxPath) || [])[p.fxAt] || ({ n: "", d: "", w: "" }) }
                    spacing: 5; bottomPadding: 3
                    Txt { visible: M.far(fx.it.n); text: fx.it.n + " how far? (feet)"; font.weight: Font.DemiBold; leftPadding: 4 }
                    Plain { visible: M.far(fx.it.n); width: parent.width; Component.onCompleted: { text = fx.it.d || ""; if (M.far(fx.it.n)) focusIt() } onEdited: { M.snap("fx:" + p.fxPath + p.fxAt); fx.it.d = text.replace(/\D/g, ""); M.view.changed(true); M.view.dirty() } onEnter: p.close(); onEsc: p.close() }
                    Txt { text: "When?"; font.weight: Font.DemiBold; leftPadding: 4 } } }
                Loader { width: parent.width; active: p.mode === "align"; visible: active; sourceComponent: Grid {
                    id: al; columns: 3; spacing: 4
                    readonly property string now: { Doc.rev; return String(M.at("det.Alignment") || "").trim().toLowerCase() }
                    component Cell: Rectangle { property string v; property string t; readonly property bool on: al.now === v.toLowerCase()
                        width: (al.width - 8) / 3; height: 46; radius: 8; color: on ? Qt.alpha(Theme.colorAccent, 0.24) : cm.containsMouse ? "#24ffffff" : "#0dffffff"
                        Txt { anchors.centerIn: parent; text: parent.t; horizontalAlignment: Text.AlignHCenter; font.weight: parent.on ? Font.DemiBold : Font.Normal; color: parent.on ? Theme.colorAccent : Theme.colorTextPrimary }
                        MouseArea { id: cm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { const v = parent.v, on = parent.on; p.close(); M.put("det.Alignment", on ? "" : v) } } }
                    Repeater { model: ["Lawful Good", "Neutral Good", "Chaotic Good", "Lawful Neutral", "True Neutral", "Chaotic Neutral", "Lawful Evil", "Neutral Evil", "Chaotic Evil", "Unaligned"]; Cell { required property string modelData; v: modelData; t: modelData.replace(" ", "\n"); Component.onCompleted: if (v === "Unaligned") width = Qt.binding(() => al.width) } } } }
                Repeater {
                    model: p.rows
                    Rectangle {
                        id: r
                        required property var modelData
                        required property int index
                        width: col.width; height: modelData.line ? 9 : 31; radius: 8; opacity: modelData.off ? 0.38 : 1
                        color: !modelData.off && !modelData.line && (rm.containsMouse || p.hi === index) ? "#17ffffff" : "transparent"
                        Rectangle { visible: !!r.modelData.line; anchors.centerIn: parent; width: parent.width - 16; height: 1; color: Theme.colorDivider }
                        Txt { id: rn; x: 10; height: parent.height; text: r.modelData.n || ""; width: Math.min(implicitWidth, parent.width - 20 - (rs.text ? Math.min(rs.implicitWidth, parent.width * 0.5) + 8 : 0)); elide: Text.ElideRight; color: r.modelData.on ? Theme.colorAccent : Theme.colorTextPrimary }
                        Txt { id: rs; text: r.modelData.s || ""; height: parent.height; anchors { right: parent.right; rightMargin: 10; left: rn.right; leftMargin: 8 } horizontalAlignment: Text.AlignRight; elide: Text.ElideRight; font.pixelSize: 11; color: Theme.colorTextTertiary }
                        MouseArea { id: rm; anchors.fill: parent; enabled: !r.modelData.off && !r.modelData.line; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: e => p.take(r.index, e.modifiers & Qt.ControlModifier) }
                    }
                }
                Txt { visible: !p.rows.length && (p.mode === "pick" || p.mode === "link"); text: p.o.empty || "Nothing found."; color: Theme.colorTextTertiary; leftPadding: 10; topPadding: 6; bottomPadding: 6; width: parent.width; wrapMode: Text.Wrap }
            }
        }
    }
}
