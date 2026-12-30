// Verbindung zwischen Model.js und Oberfläche. rev zählt bei jeder Änderung, srev nur, wenn sich mehr als ein Text ändert
// (Zeilen, Links, Schalter). Wer Werte liest, fragt rev oder srev mit ab und rechnet dadurch neu.
pragma Singleton
import QtQuick
import "Model.js" as M

QtObject {
    id: doc
    property int rev: 0
    property int srev: 0
    property int imgRev: 0
    property string saved: "Saved"
    property var top: null      // Main.qml: Dialoge, Meldungen, Aufklapplisten
    property var link: null     // Link-Modus: {id, search}; ein Klick im Bogen verlinkt dann
    property int linkHot: 0     // Maus über etwas, das sich verlinken lässt
    property var items: ({})    // Knoten → Element im Bogen
    property var page: null     // der gezeigte Bogen (scrollt)
    readonly property bool open: { srev; return !!M.C }
    readonly property bool touch: watch.touch

    Component.onCompleted: {
        M.view = {
            changed: structure => { rev++; if (structure) srev++ },
            dirty: () => { saved = "Saving…"; saver.restart() },
            toast: (t, ms, b) => top.toast(t, ms, b), ask: o => top.ask(o), pick: (a, o) => top.pick(a, o),
            go: n => go(n), hurt: n => top.hurt(n)
        }
    }
    readonly property Timer saver: Timer { interval: 350; onTriggered: doc.flush() }
    function flush() {
        if (saved === "Saved") return
        saver.stop()
        if (!M.C) return
        M.C.changed = Date.now()
        const why = store.save(M.C.id, JSON.stringify(M.C))
        saved = why ? "Not saved!" : "Saved"
        if (why) top.toast("Could not save: " + why + ". Export a backup!", 9000)
    }
    function saveOther(c) { const why = store.save(c.id, JSON.stringify(c)); if (why) top.toast("Could not save: " + why, 9000) }

    function v(p) { rev; const x = M.C ? M.at(p) : undefined; return x === undefined || x === null ? "" : x }
    function on(p) { srev; return M.C ? !!M.at(p) : false }
    readonly property var none: ({ id: "", name: "", bonus: [], dmg: [], types: [], fx: [], lvl: 0, gone: true })
    function e(p) { srev; return M.C && M.at(p) || none }
    function ids(l, lvl) { srev; return M.C ? M.S()[l].filter(e => lvl === undefined || e.lvl === lvl).map(e => e.id) : [] }
    function pic(id) { imgRev; return id ? store.imageUrl(id) : "" }

    function reg(n, it) { if (n) items[n] = it }
    function unreg(n, it) { if (n && items[n] === it) delete items[n] }
    // Zu einem Knoten springen; zugeklappte Einträge und die Slot-Tabelle gehen dafür auf
    function go(n) {
        const s = M.S()
        if (n.indexOf("f:table.") === 0 && !M.ui.table) { M.ui.table = true; srev++ }
        if (!items[n]) { const id = n.indexOf("f:") ? n : n.slice(2).split(".")[0], e = M.byId(id); if (e && n.indexOf("f:") === 0) { M.quiet(() => e.open = true); if (!items[n]) hop.to = id } }
        hop.to = items[n] ? n : hop.to || n
        hop.restart()
    }
    readonly property Timer hop: Timer {
        property string to
        interval: 60 // die Zeilen müssen erst stehen
        onTriggered: {
            let it = doc.items[to]
            if (!it && to.indexOf("f:") === 0) it = doc.items[to.slice(2).split(".")[0]]
            to = ""
            if (it && doc.page) { doc.page.show(it); it.flash() }
        }
    }
    function fold(p) { M.fold(p) }
    // Eben angelegter Eintrag: hinscrollen und in seinen Namen schreiben
    function fresh(id) { born.to = id; born.restart() }
    readonly property Timer born: Timer {
        property string to
        interval: 40
        onTriggered: { const it = doc.items[to]; if (!it || !doc.page) return; doc.page.near(it); const f = doc.page.firstField(it.parent); if (f) f.focusIt() }
    }
    function goEntry(id) { const e = M.byId(id); if (!e) return; if (M.isOpen(e) === false) M.quiet(() => e.open = true); go(id) }
}
