// Hauptfenster: Kopfzeile, Hintergrund, Bogen oder Notizen, darüber Zug, Concentration, Aufklapplisten, Dialoge
import QtQuick
import QtQuick.Window
import Nocta.Design
import Nocta.Sheets
import "Model.js" as M
import "Pdf.js" as Pdf

Window {
    id: win
    width: 1440; height: 900; minimumWidth: 560; minimumHeight: 420
    visible: true; color: "#1a2630"
    readonly property string campName: { Doc.srev; return Doc.open ? M.C.name : "" }
    title: campName ? campName + " – Character Sheets" : "Character Sheets"
    readonly property string bgId: { Doc.srev; return Doc.open ? M.C.bg || "" : "" }
    readonly property bool ownBg: bgImg.status === Image.Ready
    readonly property var softBg: ownBg ? store.soft(bgId) : null
    readonly property bool notes: { Doc.srev; return Doc.open && M.ui.tab === "notes" }
    readonly property bool sheetShown: { Doc.srev; return Doc.open && (!notes || !!M.note() && M.note().type === "sheet") }

    Component.onCompleted: {
        Doc.top = win
        const bad = []
        for (const t of store.load()) try { const c = JSON.parse(t); if (!c || !c.id || !c.sheet) throw 0; M.adopt(M.full(c)) } catch (e) { bad.push(1) }
        M.camps.sort((a, b) => (a.created || 0) - (b.created || 0))
        Doc.srev++
        watch.keys = Qt.binding(() => Doc.open && !dlg.visible && !(pop.shown && pop.mode !== "hint" && pop.mode !== "menu"))
        if (bad.length) toast(bad.length + " campaign file could not be read. It stays untouched in ~/.local/share/nocta/sheets", 12000)
        if (startFile) importFile(startFile)
    }
    onClosing: Doc.flush()
    Connections { target: watch
        function onPress(x, y) {
            tipBox.text = ""
            if (!pop.shown) return
            if (win.inPop(x, y) || pop.mode === "hint" && pop.anchor && win.within(pop.anchor, x, y)) return
            if (pop.mode === "link" && (Doc.linkHot > 0 || Doc.touch || Doc.page && x > Doc.page.leftX + Doc.page.sheetW)) return
            pop.close()
        }
        function onWheel(x, y) { tipBox.text = ""; if (pop.shown && pop.mode !== "link" && !win.inPop(x, y)) pop.close() }
        function onUndo(redo) { pop.close(); redo ? M.redo() : M.undo() }
        function onFind(step) { if (step && finder.visible) finder.step(step); else { pop.close(); finder.show() } }
        function onSaveNow() { Doc.flush(); win.toast("Saved") }
    }
    Connections { target: typeof single === "undefined" ? null : single; ignoreUnknownSignals: true; function onOpened(path) { win.raise(); win.requestActivate(); if (path) win.importFile(path) } }
    function inPop(x, y) { const p = pop.mapFromItem(root, x, y); return pop.covers(p.x, p.y) }
    function within(it, x, y) { const p = it.mapFromItem(root, x, y); return p.x >= 0 && p.y >= 0 && p.x <= it.width && p.y <= it.height }

    readonly property real concRoom: conc.conc ? conc.width + 14 : 0
    // ---- für alle anderen Dateien erreichbar über Doc.top ----
    function pick(a, o) { pop.begin("pick", a, o) }
    function hint(a, rows, cb) { pop.begin("hint", a, { items: () => rows, cb: cb }) }
    function hintMove(d) { return pop.mode === "hint" && pop.step(d) }
    function hintPicked() { if (pop.mode !== "hint" || pop.hi < 0) return false; pop.take(pop.hi); return true }
    function hintTake() { if (pop.mode === "hint" && pop.rows.length) pop.take(Math.max(0, pop.hi)) }
    function closePop() { pop.close() }
    function menu(a, rows) { pop.begin("menu", a, { items: () => rows }); pop.place(Qt.point(mouse.point.position.x, mouse.point.position.y)) }
    function editMenu(t) {
        const sel = t.selectionStart !== t.selectionEnd
        menu(t, [{ n: "Cut", s: "Ctrl+X", off: !sel, f: () => t.cut() }, { n: "Copy", s: "Ctrl+C", off: !sel, f: () => t.copy() }, { n: "Paste", s: "Ctrl+V", off: !store.clipboardHasText(), f: () => t.paste() }, { n: "Select all", s: "Ctrl+A", off: !t.length, f: () => t.selectAll() }])
        t.forceActiveFocus()
    }
    function alignMenu(a) { pop.begin("align", a, { items: () => [] }) }
    function effectMenu(a, path, i) { pop.close(); pop.fxPath = path; pop.fxAt = i
        pop.begin("effect", a, { items: () => [["fail", "On fail"], ["success", "On success"], ["hit", "On hit"], ["", "Always"]].map(w => ({ n: w[1], w: w[0], on: ((M.at(path) || [])[i] || {}).w === w[0] })), cb: x => M.ch(() => M.at(path)[i].w = x.w) }) }
    function linkMenu(id, a) {
        pop.close(); pop.node = id
        const all = () => M.entries().concat(M.fieldSources()).filter(x => x.id !== id)
        pop.begin("link", a, { keep: true, empty: "No other named entries yet.", items: () => all().map(x => { const l = M.linkBetween(id, x.id); return { n: x.n, id: x.id, on: !!l, s: l ? "linked  " + l.n + "  ✓" : x.s } }), cb: x => { M.toggleLink(id, { id: x.id, n: x.n }); flash(id) } })
        Doc.link = { id: id, senses: false }
    }
    function sensesMenu(a) {
        pop.close(); pop.node = ""
        pop.begin("link", a, { keep: true, empty: "No named entries yet. Use + for a new one.", items: () => M.entries().filter(x => x.l !== "senses").map(x => ({ n: x.n, id: x.id, on: M.inSenses(x.id), s: M.inSenses(x.id) ? "✓" : x.s })), cb: x => M.addSense(x.id) })
        Doc.link = { id: "", senses: true }
    }
    function flash(id) { const it = Doc.items[id]; if (it) it.flash() }
    function linkHit(node, ctrl) {
        if (!Doc.link) return
        if (Doc.link.senses) M.addSense(node); else { M.toggleLink(Doc.link.id, { id: node, n: M.nodeName(node) }); flash(Doc.link.id) }
        if (!ctrl) pop.close()
    }
    function ask(o) { pop.close(); dlg.show(o) }
    function pointBuy() { pop.close(); points.show() }
    function toast(t, ms, b) { note.show(t, ms, b) }
    function hurt(n) { conc.hurt(n) }
    function tip(it, t) { if (!t || !it) { tipBox.text = ""; return } tipBox.o = typeof t === "string" ? null : t; if (tipBox.o) t = (t.t + (t.v ? " = " + t.v : "")).trim(); const p = it.mapToItem(root, it.width / 2, it.height); tipBox.text = t; tipBox.at = Qt.point(p.x, p.y + 8); tipBox.over = p.y - it.height - 8 }
    function concGo() {
        const c = M.S().conc
        if (!c || !M.byId(c.id)) return toast("This concentration was started by hand, there is no entry to show")
        if (notes && !(M.note() && M.note().type === "sheet")) { M.ui.tab = "sheet"; Doc.srev++ }
        Qt.callLater(() => Doc.goEntry(c.id))
    }
    function openCamp(id) { M.open(id) }
    function home() { finder.hide(); Doc.flush(); pop.close(); M.close() }
    function tab(t) { pop.close(); M.ui.tab = t; Doc.srev++ }

    // ---- Dateien und Bilder ----
    readonly property var pics: ["*.png", "*.jpg", "*.jpeg", "*.webp", "*.gif", "*.bmp", "*.svg"]
    function choose(tag) { if (tag === "note" && Doc.page && Doc.page.cursor !== undefined) spot = Doc.page.cursor; store.pick(tag, "Pictures", pics) }
    property int spot: -1
    Connections { target: store
        function onPicked(tag, path) { if (tag === "dnd") win.importFile(path); else win.addPicture(tag, "file://" + path.split("/").map(encodeURIComponent).join("/")) }
        function onPickFailed(why) { win.toast("The file picker did not open (" + why + "). You can drop the file into this window instead.", 9000) } }
    function addPicture(tag, url) {
        const id = store.addImage(url, tag === "bg" ? 2560 : 1600)
        if (!id) return toast("That picture could not be read")
        usePicture(tag, id, decodeURIComponent(String(url)).split("/").pop())
    }
    function usePicture(tag, id, name) {
        if (tag.indexOf("cover:") === 0) { const c = M.camps.find(c => c.id === tag.slice(6)); if (c) { c.cover = id; Doc.saveOther(c); Doc.srev++ } return }
        if (!Doc.open) return
        if (tag === "bg") { M.snap(); M.C.bg = id; M.view.changed(true); M.view.dirty() }
        else if (tag === "portrait") M.put("portrait", id)
        else if (tag === "note") {
            const n = M.note(); if (!n || n.type !== "md") return
            const at = spot >= 0 ? Math.min(spot, n.text.length) : n.text.length; spot = -1
            M.snap(); n.text = n.text.slice(0, at) + "\n![" + name.replace(/[\[\]\n]/g, "") + "](img:" + id + ")\n" + n.text.slice(at); M.view.changed(true); M.view.dirty()
        }
    }
    function pastePicture() { if (!notes || !M.note() || M.note().type !== "md" || !store.clipboardHasImage()) return false; if (Doc.page && Doc.page.cursor !== undefined) spot = Doc.page.cursor; const id = store.pasteImage(); if (id) usePicture("note", id, "picture"); return !!id }
    // Erst Ort und Namen wählen, dann schreiben. Der Inhalt steht schon fest, wenn das Fenster aufgeht
    property var placing: null
    function place(name, ext, then) { if (placing) return toast("The save window is already open"); placing = then; store.place(name, ext) }
    Connections { target: store; function onPlaced(path) { const f = win.placing; win.placing = null; if (path && f) f(path) } }
    function saved(r) { if (r.error) toast("Could not save: " + r.error, 9000); else toast("Saved as " + r.file + (r.note ? ", but without clickable links (" + r.note + ")" : ""), 9000, ["Open folder", () => store.showFolder(r.path)]) }
    function exportCamp(id) {
        Doc.flush()
        const c = M.camps.find(c => c.id === id), images = {}, lost = []
        for (const i of M.imgIds(c)) { const d = store.imageData(i); if (d) images[i] = d; else lost.push(i) }
        const text = JSON.stringify({ format: "nocta-sheets", version: 1, campaign: c, images: images })
        place(c.name || "campaign", "dnd", p => saved(store.write(p, text)))
    }
    function saveNote() { const n = M.note(), text = M.noteFile(n, i => store.imageData(i)); place(n.title || "note", "md", p => saved(store.write(p, text))) }
    function exportPdf() {
        Doc.flush()
        let doc; try { doc = Pdf.make() } catch (e) { return saved({ error: String(e) }) }
        place(M.S().name || M.C.name || "Character", "pdf", p => { toast("Making the PDF…", 60000); pdfT.go = () => store.pdf(doc, p); pdfT.restart() })
    }
    Timer { id: pdfT; property var go; interval: 60; onTriggered: win.saved(go()) }
    function importFile(path) {
        const d = M.parseDnd(store.read(path))
        if (!d) return toast("This is not a .dnd campaign file")
        const take = () => {
            Doc.flush()
            for (const i in d.images) store.putImage(i, d.images[i])
            if (M.camps.some(c => c.id === d.camp.id)) store.keepOld(d.camp.id)
            const why = store.save(d.camp.id, JSON.stringify(d.camp))
            if (why) return toast("Could not save: " + why, 9000)
            M.adopt(d.camp); Doc.imgRev++; M.open(d.camp.id)
            const s = M.C.sheet, n = M.flat(M.LK.map(l => s[l[0]])).length
            toast("Opened " + (d.camp.name || "campaign") + ": " + n + " entries, " + s.links.length + " links, " + d.camp.notes.length + " notes, " + Object.keys(d.images).length + " pictures", 7000)
        }
        const old = M.camps.find(c => c.id === d.camp.id), a = old && old.changed || 0, b = d.camp.changed || 0
        if (!old) return take()
        ask({ title: "“" + old.name + "” is already here", text: "The version in the file is " + (b > a ? "newer than" : b < a ? "OLDER than" : "as old as") + " the one on this computer. Replace it?", yes: "Replace", cb: take })
    }

    // ---- einen Eintrag auf Senses ziehen ----
    property var dragging: null
    property string dropTo: "" // Liste unter der Maus, in die der gezogene Eintrag käme
    property point at
    function dragStart(path, area, e) {
        if (Doc.touch || Doc.link || !Doc.page || !Doc.page.sections) return
        const x = M.at(path.replace(/\.name$/, ""))
        if (!x || !x.name || M.S().senses.indexOf(x) >= 0 || /^ac/.test(path)) return
        pop.close(); root.forceActiveFocus(); dragging = x; dragMove(area, e)
    }
    function dragMove(area, e) { at = area.mapToItem(root, e.x, e.y); const p = Doc.page && Doc.page.sections, on = k => !!p && !!p[k] && !!p[k].parent && within(p[k], at.x, at.y), l = M.listOf(dragging.id)
        dropTo = on("senses") ? "senses" : M.FEATS[l] ? Object.keys(M.FEATS).find(k => k !== l && on(k.toLowerCase())) || "" : "" }
    function dragEnd(ok) { const x = dragging, to = dropTo; dragging = null; dropTo = ""; if (ok && x && to) { if (to === "senses") M.addSense(x.id); else M.moveTo(x.id, to) } }
    Timer { running: !!win.dragging; repeat: true; interval: 16; onTriggered: { const f = Doc.page.flick, k = win.at.y < 130 ? -14 : win.at.y > win.height - 50 ? 14 : 0; if (k) f.contentY = Math.max(0, Math.min(f.most, f.contentY + k)) } }

    Item {
        id: root
        anchors.fill: parent; focus: true
        Keys.onEscapePressed: { if (win.dragging) win.dragEnd(false); pop.close() }
        HoverHandler { id: mouse }
        Image { anchors.fill: parent; source: "qrc:/wall.png"; fillMode: Image.PreserveAspectCrop; visible: !win.ownBg; asynchronous: false }
        Image { id: bgImg; anchors.fill: parent; source: Doc.pic(win.bgId); fillMode: Image.PreserveAspectCrop; visible: win.ownBg; asynchronous: true }
        Rectangle { anchors.fill: parent; visible: win.ownBg; color: "#570e161c" }
        DropArea { anchors.fill: parent; onDropped: d => { const u = d.hasUrls ? String(d.urls[0]) : ""; if (/\.dnd$/i.test(u)) { d.accept(); win.importFile(decodeURIComponent(u.replace(/^file:\/\//, ""))) } } }

        Item {
            id: stage; y: head.height; width: parent.width; height: parent.height - y; clip: true
            // Neuer Bogen, neue Seite: So bleibt nichts vom vorigen stehen
            readonly property string what: { Doc.srev; return !Doc.open ? "home" : M.ui.tab === "notes" ? "notes:" + M.C.id : "sheet:" + M.C.id }
            Repeater { model: [stage.what]; Loader { required property string modelData; width: stage.width; height: stage.height; sourceComponent: modelData === "home" ? campC : modelData.indexOf("notes") === 0 ? notesC : sheetC
                NumberAnimation on opacity { from: 0; to: 1; duration: Theme.durationNormal } } }
            Component { id: campC; Campaigns {} }
            Component { id: notesC; Notes {} }
            Component { id: sheetC; SheetPage {} }
            Loader { anchors.fill: parent; active: Doc.open && !win.notes; sourceComponent: Turn {} }
            Conc { id: conc; visible: Doc.open; offer: !win.notes; readonly property bool low: parent.width < 1120 && !win.notes; x: low ? 20 : parent.width - width - 20; y: low ? parent.height - 62 : 8 }
        }

        Rectangle {
            id: head
            width: parent.width; height: 53; color: "#8c1e2e39"
            Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: "#1fffffff" }
            Row { x: 16; height: parent.height; spacing: 10
                Btn { visible: Doc.open; text: win.width < 900 ? "‹" : "‹ Campaigns"; anchors.verticalCenter: parent.verticalCenter; onHit: win.home() }
                Txt { text: Doc.open ? win.campName : "Campaigns"; font { pixelSize: 15; weight: Font.DemiBold } height: parent.height; width: Math.min(implicitWidth, Math.max(60, win.width - (Doc.open ? 792 : 380))); elide: Text.ElideRight }
                Rectangle { visible: Doc.open; anchors.verticalCenter: parent.verticalCenter; width: tabs.width + 6; height: 35; radius: 17.5; color: "#38000000"
                    Row { id: tabs; x: 3; y: 3; Repeater { model: [["sheet", "Sheet"], ["notes", "Notes"]]; Rectangle { required property var modelData; readonly property bool on: win.notes === (modelData[0] === "notes"); width: tt.implicitWidth + 32; height: 29; radius: 14.5; color: on ? Qt.alpha(Theme.colorAccent, 0.22) : "transparent"; Behavior on color { ColorAnimation { duration: Theme.durationNormal } }
                        Txt { id: tt; anchors.centerIn: parent; text: parent.modelData[1]; font.weight: Font.Medium; color: parent.on ? Theme.colorTextPrimary : Theme.colorTextSecondary }
                        Accessible.role: Accessible.PageTab; Accessible.name: modelData[1]
                        MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: win.tab(parent.modelData[0]) } } } } } }
            Row { anchors { right: parent.right; rightMargin: 16 } height: parent.height; spacing: 8
                Txt { visible: Doc.open; text: Doc.saved; font.pixelSize: 11; color: Doc.saved === "Not saved!" ? Theme.colorDanger : Theme.colorTextTertiary; height: parent.height }
                Icon { visible: Doc.open; name: "find"; tip: "Find (Ctrl+F)"; anchors.verticalCenter: parent.verticalCenter; onHit: finder.show() }
                Icon { visible: Doc.open; name: "undo"; tip: "Undo (Ctrl+Z)"; anchors.verticalCenter: parent.verticalCenter; onHit: M.undo() }
                Icon { visible: Doc.open; name: "redo"; tip: "Redo (Ctrl+Shift+Z)"; anchors.verticalCenter: parent.verticalCenter; onHit: M.redo() }
                Btn { visible: Doc.open; text: "Background"; anchors.verticalCenter: parent.verticalCenter; onHit: win.pick(this, { items: () => [{ n: "Choose a picture…", k: 1 }, { n: "Nocta wallpaper", on: !win.bgId }], cb: x => { if (x.k) win.choose("bg"); else { M.snap(); M.C.bg = ""; M.view.changed(true); M.view.dirty() } } }) }
                Btn { visible: win.sheetShown; text: win.width < 900 ? "PDF" : "Export PDF"; anchors.verticalCenter: parent.verticalCenter; onHit: win.exportPdf() }
                Btn { visible: Doc.open; text: win.width < 900 ? ".dnd" : "Export .dnd"; anchors.verticalCenter: parent.verticalCenter; onHit: win.exportCamp(M.C.id) }
                Btn { visible: !Doc.open; text: "Open .dnd file"; anchors.verticalCenter: parent.verticalCenter; onHit: store.pick("dnd", "Campaign files", ["*.dnd", "*.json"]) }
                Btn { visible: !Doc.open; kind: "primary"; text: "New campaign"; anchors.verticalCenter: parent.verticalCenter; onHit: win.ask({ title: "New campaign", yes: "Create", input: "", cb: v => { const c = M.create(v); Doc.saveOther(c); win.openCamp(c.id) } }) } }
        }

        Find { id: finder; z: 28; x: parent.width - width - 14; y: 5 }
        PointBuy { id: points; z: 29 }
        Pop { id: pop; z: 30 }
        Rectangle { visible: !!win.dragging; z: 40; x: win.at.x + 12; y: win.at.y + 10; width: gt.implicitWidth + 28; height: 36; radius: 11; color: "#22313c"; border { width: 1; color: Theme.colorAccent } Txt { id: gt; anchors.centerIn: parent; font.weight: Font.DemiBold; color: Theme.colorAccent; text: win.dragging ? win.dragging.name : "" } }
        Rectangle {
            id: tipBox
            property string text
            property point at
            property real over
            property var o: null      // Herkunft eines Werts (Why.qml), sonst nur text
            visible: text !== "" && !pop.shown; z: 50; color: "#f51a2832"; radius: 8; border { width: 1; color: "#3dffffff" }
            width: o ? wh.width + 24 : Math.min(300, tx.implicitWidth + 20); height: (o ? wh.implicitHeight + 6 : tx.height) + 12
            x: Math.max(6, Math.min(root.width - width - 6, at.x - width / 2)); y: at.y + height > root.height - 4 ? over - height : at.y
            Txt { id: tx; visible: !tipBox.o; x: 10; y: 6; width: Math.min(280, implicitWidth); wrapMode: Text.Wrap; font.pixelSize: 12; text: tipBox.text; color: Theme.colorTextSecondary }
            Column { id: wh; objectName: "why"; visible: !!tipBox.o; x: 12; y: 9; spacing: 3
                readonly property var rows: tipBox.o && tipBox.o.rows || []
                readonly property real most: 330
                property real nw: 0
                property real vw: 0
                onRowsChanged: { let a = 0, b = 0; for (const r of rows) { wm.text = r.n; a = Math.max(a, wm.advanceWidth); wm.text = r.v; b = Math.max(b, wm.advanceWidth) } nw = Math.min(150, a + 2); vw = b + 4 }
                TextMetrics { id: wm; font { family: Theme.fontFamily; pixelSize: 12; weight: Font.DemiBold } }
                Txt { width: Math.min(wh.most, implicitWidth); wrapMode: Text.Wrap; font.weight: Font.DemiBold; text: tipBox.o ? tipBox.text : "" }
                Repeater { model: wh.rows; Row { required property var modelData; spacing: 10
                    Txt { width: wh.nw; text: parent.modelData.n; font.pixelSize: 12; elide: Text.ElideRight; color: Theme.colorTextSecondary }
                    Txt { width: wh.vw; text: parent.modelData.v; font { pixelSize: 12; weight: Font.DemiBold } horizontalAlignment: Text.AlignRight; color: Theme.colorAccent }
                    Txt { visible: text !== ""; width: Math.min(implicitWidth, wh.most - wh.nw - wh.vw - 20); wrapMode: Text.Wrap; text: parent.modelData.s; font.pixelSize: 11; color: Theme.colorTextTertiary } } }
                Txt { visible: text !== ""; width: Math.min(wh.most, implicitWidth); wrapMode: Text.Wrap; font.pixelSize: 11; color: Theme.colorDanger; text: tipBox.o && tipBox.o.err || "" }
                Txt { visible: text !== ""; width: Math.min(wh.most, implicitWidth); wrapMode: Text.Wrap; font.pixelSize: 11; color: Theme.colorTextTertiary; text: tipBox.o && tipBox.o.note || "" } }
        }
        Rectangle {
            id: note
            property var b: null
            function show(t, ms, bt) { nt.text = t; b = bt || null; opacity = 1; nm.interval = ms || 3500; nm.restart() }
            Timer { id: nm; onTriggered: note.opacity = 0 }
            z: 60; visible: opacity > 0; opacity: 0; Behavior on opacity { NumberAnimation { duration: Theme.durationFast } }
            anchors { bottom: parent.bottom; bottomMargin: 22; horizontalCenter: parent.horizontalCenter }
            readonly property real room: root.width * 0.88 - 36 - (nb.visible ? nb.width + 12 : 0)
            width: nr.width + (nb.visible ? 27 : 36); height: Math.max(38, nt.height + 18); radius: 19; color: "#22313c"; border { width: 1; color: "#3dffffff" }
            Accessible.role: Accessible.AlertMessage; Accessible.name: nt.text
            Row { id: nr; x: 18; anchors.verticalCenter: parent.verticalCenter; spacing: 12
                Txt { id: nt; width: Math.min(implicitWidth, note.room); wrapMode: Text.Wrap; anchors.verticalCenter: parent.verticalCenter }
                Btn { id: nb; small: true; visible: !!note.b; text: note.b ? note.b[0] : ""; anchors.verticalCenter: parent.verticalCenter; onHit: { const f = note.b[1]; note.opacity = 0; f() } } }
        }
        Rectangle {
            id: dlg
            property var o: ({})
            visible: false; z: 55; anchors.fill: parent; color: "#8c000000"
            function show(x) { o = x; di.text = x.input || ""; visible = true; if (x.input !== undefined) di.focusIt(); else ok.forceActiveFocus() }
            function end(y) { if (!visible) return; visible = false; root.forceActiveFocus(); const f = o.cb, t = di.text; if (y) f(t) }
            Keys.onEscapePressed: end(false)
            MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onClicked: dlg.end(false); onWheel: e => e.accepted = true }
            Item { anchors.centerIn: parent; width: Math.min(420, root.width * 0.92); height: dc.implicitHeight + 44
                GlassCard { x: -pad; y: -pad; width: parent.width + 2 * pad; height: parent.height + 2 * pad; tint: "#fa263642"; shine: 0.4 }
                MouseArea { anchors.fill: parent }
                Column { id: dc; x: 22; y: 22; width: parent.width - 44; spacing: 10
                    Txt { width: parent.width; wrapMode: Text.Wrap; text: dlg.o.title || ""; font { pixelSize: 17; weight: Font.DemiBold } }
                    Txt { visible: text !== ""; width: parent.width; wrapMode: Text.Wrap; text: dlg.o.text || ""; color: Theme.colorTextSecondary; lineHeight: 1.3 }
                    Plain { id: di; visible: dlg.o.input !== undefined; width: parent.width; onEnter: dlg.end(true); onEsc: dlg.end(false) }
                    Row { anchors.right: parent.right; topPadding: 8; spacing: 8; Btn { text: "Cancel"; onHit: dlg.end(false) } Btn { id: ok; kind: "primary"; text: dlg.o.yes || "OK"; onHit: dlg.end(true) } } } }
        }
    }
}
