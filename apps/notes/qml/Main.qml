// Notizen: Bibliothek und Schreibfläche. Hier liegen auch alle Einstellungen (cfg), damit
// Werkzeugleiste, Waffenrad und Fläche dieselben Werte sehen.
import QtQuick
import QtQuick.Window
import Nocta.Design

Window {
    id: win
    width: 1180; height: 800
    minimumWidth: 620; minimumHeight: 460
    visible: true
    color: "transparent"
    title: order.filter(x => x.path).map(x => library.title(x.path)).filter((x, i, l) => l.indexOf(x) === i).concat([appName]).join(" – ")

    readonly property var globs: ["*.pdf", "*.png", "*.jpg", "*.jpeg", "*.webp", "*.gif", "*.bmp", "*.svg", "*.tif", "*.tiff"]
    readonly property var penKinds: ["gel", "fountain", "ballpoint", "fineliner", "highlighter"]
    readonly property var defaults: ({
        tool: "gel", snap: true, stabilize: 0.45, gain: 1, straighten: true, palm: 1, finger: false, sound: 0.4, math: true, decimalSign: "", button: "wheel", recent: [],
        pens: {
            gel: { color: "#1f3a93", width: 0.6, colors: ["#1f3a93", "#1c2733", "#c0392b", "#2e8b57"], widths: [0.4, 0.6, 1.0] },
            fountain: { color: "#1c2733", width: 0.7, colors: ["#1c2733", "#1f3a93", "#5a2a82"], widths: [0.5, 0.7, 1.2] },
            ballpoint: { color: "#1c2733", width: 0.5, colors: ["#1c2733", "#2a6fdb", "#c0392b"], widths: [0.3, 0.5, 0.8] },
            fineliner: { color: "#1c2733", width: 0.4, colors: ["#1c2733", "#2a9d8f", "#d9822b"], widths: [0.2, 0.4, 0.7] },
            highlighter: { color: "#ffe14d", width: 5, colors: ["#ffe14d", "#9cf06b", "#7fe3ff", "#ff9ecb"], widths: [3, 5, 8] }
        },
        eraser: { size: 4, sizes: [2, 4, 9], mode: "exact", markerOnly: false },
        text: { family: "", size: 14, color: "#1c2733", colors: ["#1c2733", "#1f3a93", "#c0392b", "#2e8b57"], bold: false, italic: false, aligned: true, frame: true },
        note: { fill: "#ffe98a" },
        split: { wide: "row", tall: "column", ratio: 0.5 },
        lasso: { rect: false }, laser: { trail: true, seconds: 1.5, color: "#ff463c" },
        rail: "left",
        bar: { position: "top", at: 0.5, order: ["gel", "fountain", "ballpoint", "fineliner", "highlighter", "eraser", "lasso", "text", "note", "image", "ruler", "geo", "laser", "hand"], hidden: [] },
        wheel: [{ tool: "gel", color: "#1f3a93", width: 0.6 }, { tool: "gel", color: "#c0392b", width: 0.6 }, { tool: "highlighter", color: "#ffe14d", width: 5 }, { tool: "eraser", width: 4 },
            { tool: "lasso" }, { tool: "fountain", color: "#1c2733", width: 0.8 }, { tool: "highlighter", color: "#7fe3ff", width: 5 }, { tool: "fineliner", color: "#1c2733", width: 0.4 }]
    })
    property var cfg: merge(defaults, earlier(library.loadSettings() || {}))
    property string previous: ""

    // Bis zu sechs Notizbücher in einem Fenster, auch dasselbe mehrmals
    readonly property int most: 6
    property var pane: one        // hier wird gearbeitet
    property var order: []        // alle offenen, von links oder oben gezählt
    property var stack: []        // dieselben, zuletzt benutzte zuerst: so liegen sie hintereinander
    ListModel { id: spares }      // Flächen über die erste hinaus, erst wenn jemand etwas daneben öffnet
    function free() {
        if (!one.path) return one
        for (let i = 0; i < more.count; i++) if (!more.itemAt(i).path) return more.itemAt(i)
        spares.append({})
        return more.itemAt(more.count - 1)
    }
    readonly property bool split: order.length > 1
    readonly property int half: Math.floor(order.length / 2) // so viele liegen links oder oben, bei dreien also eins groß
    readonly property string shape: stage.width >= stage.height ? "wide" : "tall" // quer und hochkant merken sich ihre eigene Anordnung
    readonly property bool piled: split && cfg.split[shape] === "behind" // hintereinander, vorn liegt `pane`
    readonly property bool row: cfg.split[shape] !== "column"
    readonly property size peek: Qt.size(order.length > 2 ? 12 : 20, 40) // so viel schaut je Notizbuch hervor: rechts und oben
    property real slide: 0                       // 0…1: das vordere ist zur Seite gezogen
    property int slideTo: 1
    readonly property real gap: 12
    property real cut: cfg.split.ratio
    readonly property real cutAt: { const all = (row ? stage.width : stage.height) - gap, least = Math.min(300, all / 2); return Math.round(Math.max(least, Math.min(all - least, all * cut))) }
    readonly property var covers: [offerSheet, bookSheet, divider, pill, tab]
    function place(e) {
        const n = order.length, i = order.indexOf(e)
        if (n < 2 || i < 0) return Qt.rect(stage.x, stage.y, stage.width, stage.height)
        if (piled) { // alle gleich groß, so muss beim Wechseln nichts neu gezeichnet werden
            const at = Math.max(0, stack.indexOf(e)), s = at ? at - slide : 0
            return Qt.rect(stage.x + s * peek.width + (at ? 0 : slideTo * slide * (stage.width + 30)), stage.y + (1 - s / (n - 1)) * peek.height, stage.width - (n - 1) * peek.width, stage.height - peek.height)
        }
        // Zwei Hälften, in jeder liegen mehrere gleich groß quer dazu
        const a = i < half, m = a ? half : n - half, j = a ? i : i - half
        const from = a ? 0 : cutAt + gap, size = a ? cutAt : (row ? stage.width : stage.height) - cutAt - gap
        const all = (row ? stage.height : stage.width) + gap, lo = Math.round(all * j / m), hi = Math.round(all * (j + 1) / m) - gap
        return row ? Qt.rect(stage.x + from, stage.y + lo, size, hi - lo) : Qt.rect(stage.x + lo, stage.y + from, hi - lo, size)
    }
    function focusPane(e) { if (pane === e || !e.path) return; const was = pane; pane = e; stack = [e].concat(stack.filter(x => x !== e)); was.canvas.rest() }
    // Das nächste nach vorn: das vordere gleitet zur Seite und liegt danach gleich dahinter
    function lead(e) { if (e !== stack[0] && e !== stack[1]) stack = [stack[0], e].concat(stack.filter(x => x !== e && x !== stack[0])) }
    function bringForward() {
        if (!piled) return
        const e = stack[1]
        focusPane(e); slide = 0; e.canvas.forceActiveFocus()
    }
    function arrange(how) { slide = 0; setPart("split", { [shape]: how }) }
    onPiledChanged: { sliding.stop(); slide = 0 }
    SequentialAnimation {
        id: sliding
        property bool over: true
        function go(done) { over = done; restart() }
        NumberAnimation { target: win; property: "slide"; to: sliding.over ? 1 : 0; duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
        ScriptAction { script: if (sliding.over) win.bringForward() }
    }
    function chooseBook(e) { focusPane(e); bookSheet.start() }
    function openBeside(p) {
        const at = pane.path === p ? pane.canvas.currentPage : -1, was = order, e = free(), next = order.slice()
        next.splice(order.indexOf(pane) + 1, 0, e)
        order = next; stack = stack.concat([e])
        if (!e.open(p)) { order = was; stack = stack.filter(x => x !== e); return }
        if (at >= 0) e.canvas.goToPage(at)
        focusPane(e)
    }
    function paneClosed(e) {
        sliding.stop(); slide = 0
        order = order.filter(x => x !== e); stack = stack.filter(x => x !== e)
        if (order.length) { pane = stack[0]; pane.canvas.forceActiveFocus(); return }
        pane = one
        view.visible = true; view.reload(); enter.restart()
    }
    readonly property var eraserModes: [{ value: "exact", label: qsTr("Nur in der Lupe") }, { value: "part", label: qsTr("Teilstrich") }, { value: "whole", label: qsTr("Ganzer Strich") }]
    readonly property var noteColors: ["#ffe98a", "#ffc7d6", "#bfe6ff", "#cbf0b4", "#ffd2a1", "#dccbff", "#ffffff"]
    function earlier(c) { if (c.eraser && c.eraser.whole && !c.eraser.mode) c.eraser = Object.assign({}, c.eraser, { mode: "whole" }); return c } // bis 26.12.2026
    function merge(a, b) {
        const out = Object.assign({}, a)
        for (const k in b) {
            if (!(k in a)) { out[k] = b[k]; continue }
            if (a[k] && typeof a[k] === "object" && !Array.isArray(a[k])) out[k] = b[k] && typeof b[k] === "object" ? merge(a[k], b[k]) : a[k]
            else if (Array.isArray(a[k]) === Array.isArray(b[k]) && typeof a[k] === typeof b[k]) out[k] = b[k]
        }
        return out
    }
    Component.onDestruction: if (keep.running) library.saveSettings(cfg)
    function set(o) { cfg = Object.assign({}, cfg, o); keep.restart() }
    function setPart(part, o) { set({ [part]: Object.assign({}, cfg[part], o) }) }
    function setPen(tool, o) { setPart("pens", { [tool]: Object.assign({}, cfg.pens[tool], o) }) }
    Timer { id: keep; interval: 600; onTriggered: library.saveSettings(win.cfg) }

    function isPen(t) { return penKinds.includes(t) }
    function choose(t) { if (t === cfg.tool) return; previous = cfg.tool; set({ tool: t }) }
    function toolName(t) {
        return ({ gel: qsTr("Gelstift"), fountain: qsTr("Füller"), ballpoint: qsTr("Kuli"), fineliner: qsTr("Fineliner"), highlighter: qsTr("Textmarker"), eraser: qsTr("Radierer"), lasso: qsTr("Lasso"),
            text: qsTr("Tippen"), note: qsTr("Haftnotiz"), image: qsTr("Bilder und Felder bewegen"), laser: qsTr("Laserpointer"), hand: qsTr("Hand"), ruler: qsTr("Lineal"), geo: qsTr("Geodreieck") })[t] || t
    }
    function setText(o) { if ("fill" in o) setPart("note", { fill: o.fill }); else setPart("text", o); pane.canvas.styleText(o) }
    function noteColor(c) { set({ recent: [c].concat(cfg.recent.filter(x => x !== c)).slice(0, 12) }) }
    function addColor(tool, c) { const p = cfg.pens[tool]; setPen(tool, { color: c, colors: p.colors.includes(c) ? p.colors : p.colors.concat([c]) }); noteColor(c) }
    function replaceColor(tool, i, c) { const l = cfg.pens[tool].colors.slice(); l[i] = c; setPen(tool, { color: c, colors: l }); noteColor(c) }
    function removeColor(tool, i) { const p = cfg.pens[tool]; if (p.colors.length < 2) return; const l = p.colors.slice(); const gone = l.splice(i, 1)[0]; setPen(tool, { colors: l, color: p.color === gone ? l[0] : p.color }) }
    function widthsOf(tool) { return isPen(tool) ? cfg.pens[tool].widths : cfg.eraser.sizes }
    function putWidths(tool, l) { if (isPen(tool)) setPen(tool, { widths: l }); else setPart("eraser", { sizes: l }) }
    function addWidth(tool, w) { const l = widthsOf(tool); if (!l.some(x => Math.abs(x - w) < 0.001)) putWidths(tool, l.concat([w]).sort((a, b) => a - b)) }
    function replaceWidth(tool, i, w) { const l = widthsOf(tool).slice(); l[i] = w; putWidths(tool, l) }
    function removeWidth(tool, i) { const l = widthsOf(tool).slice(); if (l.length < 2) return; l.splice(i, 1); putWidths(tool, l) }
    function moveTool(i, d) { const l = cfg.bar.order.slice(); const x = l.splice(i, 1)[0]; l.splice(i + d, 0, x); setPart("bar", { order: l }) }
    function showTool(t, on) { setPart("bar", { hidden: on ? cfg.bar.hidden.filter(x => x !== t) : cfg.bar.hidden.concat([t]) }) }

    // Waffenrad
    function currentSlot() { const t = cfg.tool; return isPen(t) ? { tool: t, color: cfg.pens[t].color, width: cfg.pens[t].width } : t === "eraser" ? { tool: t, width: cfg.eraser.size } : { tool: t } }
    function setSlot(i, s) { const l = cfg.wheel.slice(); l[i] = s; set({ wheel: l }) }
    function resizeWheel(n) { const l = cfg.wheel.slice(0, n); while (l.length < n) l.push(null); set({ wheel: l }) }
    function useSlot(s) {
        if (isPen(s.tool)) setPen(s.tool, { color: s.color, width: s.width })
        else if (s.tool === "eraser" && s.width) setPart("eraser", { size: s.width })
        choose(s.tool)
    }

    property string toast: ""
    function say(t) { toast = t; toastTimer.restart() }
    Timer { id: toastTimer; interval: 4500; onTriggered: win.toast = "" }

    // Datei: fragen, ob aufs Blatt oder als Seiten
    property string offered: ""
    function offer(file) { offered = file; offerSheet.info = library.fileInfo(file); offerSheet.page = 1; offerSheet.open() }
    function importBook(file, name, cover) {
        const r = library.createNotebook(view.dir, name || library.fileInfo(file).name, { kind: "blank" }, cover || "#3f6fb0")
        if (r.error) return say(r.error)
        openBook(r.path)
        one.insert(file, true)
    }
    function openBook(p) { if (one.open(p)) { pane = one; order = stack = [one]; view.visible = false; enter.restart() } }

    Connections {
        target: library
        function onPicked(tag, paths) {
            if (tag === "insert") win.offer(paths[0])
            else if (tag === "import") win.importBook(paths[0])
            else if (tag === "create") view.useFile(paths[0])
            else if (tag === "export") pane.runExport(paths[0])
        }
        function onFailed(error) { win.say(error) }
        function onExportDone(error, target) { win.say(error ? qsTr("Export fehlgeschlagen: ") + error : qsTr("Gespeichert: ") + target.split("/").pop()) }
    }
    Component.onCompleted: {
        if (!startFile) return
        if (startFile.endsWith(".nocta-notiz")) openBook(startFile); else importBook(startFile)
    }
    onClosing: (c) => {
        if (device.android) { c.accepted = false; return goBack() }
        if (keep.running) library.saveSettings(cfg); for (const e of order.slice()) e.leave()
    }

    Backdrop { visible: device.android; anchors.fill: parent } // am Laptop scheint hier das Glas des Compositors durch
    // Was frei bleibt neben Statusleiste, Kamera, Gestenleiste und Tastatur
    Item { id: stage; anchors { fill: parent; leftMargin: device.left; topMargin: device.top; rightMargin: device.right; bottomMargin: Math.max(device.bottom, device.keyboard) } }
    readonly property bool narrow: stage.width < 600 // Handy hochkant
    // Zurück-Geste: erst Offenes schließen, dann eine Ebene hoch, am Ende geht die App nur in den Hintergrund
    function goBack() { if (bookSheet.visible) bookSheet.close(); else if (offerSheet.visible) offerSheet.close(); else if (pane.path) pane.goBack(); else if (!view.goBack()) device.toBack() }
    Connections {
        target: Qt.application
        enabled: device.android // danach darf Android die App jederzeit beenden
        function onStateChanged() { if (Qt.application.state === Qt.ApplicationActive) return; for (const e of win.order) e.canvas.saveNow(); library.saveSettings(win.cfg) }
    }
    LibraryView { id: view; anchors.fill: stage; app: win; onOpenBook: (p) => win.openBook(p) }
    component Pane: Editor {
        id: e
        readonly property rect spot: win.place(e)
        app: win; visible: path !== ""
        x: spot.x; y: spot.y; width: spot.width; height: spot.height
        behind: win.piled && win.pane !== e; enabled: !behind; z: win.piled ? win.order.length - win.stack.indexOf(e) : 0
        onClosed: win.paneClosed(e)
        Rectangle { // Karte: sonst schiene das hintere durch das vordere
            visible: win.piled; z: -1; anchors.fill: parent; radius: Theme.radiusLg; color: e.behind ? "#2f424f" : Theme.colorSurfaceSunken; border.width: 1; border.color: Theme.colorEdgeLight
            Repeater { model: e.behind ? 0 : 6; delegate: Rectangle { required property int index; z: -1; anchors.fill: parent; anchors.margins: -2 * (index + 1); radius: parent.radius + 2 * (index + 1); color: "#12000000" } }
        }
        Rectangle { visible: e.behind || (dm.gone !== 0 && (dm.gone < 0) === (win.order.indexOf(e) < win.half)); z: 50; anchors.fill: parent; radius: Theme.radiusLg; color: "#000000"; opacity: 0.2 * (1 - win.slide) }
    }
    Pane { id: one }
    Repeater { id: more; model: spares; delegate: Pane {} }
    Item { // Teiler: ziehen verschiebt, die Knöpfe tauschen die Seiten und legen sie neben- oder untereinander
        id: divider
        visible: win.split && !win.piled
        x: stage.x + (win.row ? win.cutAt - 4 : 0); y: stage.y + (win.row ? 0 : win.cutAt - 4)
        width: win.row ? win.gap + 8 : stage.width; height: win.row ? stage.height : win.gap + 8
        Rectangle {
            anchors.centerIn: parent; width: win.row ? (dm.pressed ? 5 : 3) : parent.width - 24; height: win.row ? parent.height - 24 : (dm.pressed ? 5 : 3); radius: 2
            color: dm.pressed || dm.containsMouse ? Theme.colorAccent : Theme.colorEdgeLight
            Behavior on color { ColorAnimation { duration: Theme.durationHover } }
        }
        MouseArea {
            id: dm; anchors.fill: parent; hoverEnabled: true; preventStealing: true
            cursorShape: win.row ? Qt.SplitHCursor : Qt.SplitVCursor
            property real from
            property real reach: 0.5 // wohin der Finger will, auch wenn der Teiler nicht weiter kann
            onPressed: (m) => { reach = 0.5; const q = mapToItem(stage, m.x, m.y); from = (win.row ? q.x : q.y) - win.cutAt }
            onPositionChanged: (m) => {
                if (!pressed) return
                const q = mapToItem(stage, m.x, m.y), all = (win.row ? stage.width : stage.height) - win.gap
                const f = ((win.row ? q.x : q.y) - from) / all
                reach = f
                win.cut = Math.max(0.1, Math.min(0.9, Math.abs(f - 0.5) < 0.015 ? 0.5 : f)) // Mitte zieht an
            }
            onReleased: {
                if (!gone) return win.setPart("split", { ratio: win.cutAt / ((win.row ? stage.width : stage.height) - win.gap) })
                const l = gone < 0 ? win.order.slice(win.half) : win.order.slice(0, win.half), e = l.includes(win.pane) ? win.pane : l[0]
                win.cut = win.cfg.split.ratio; reach = 0.5
                win.focusPane(e); win.arrange("behind"); e.canvas.forceActiveFocus()
            }
            readonly property int gone: reach < 0.12 ? -1 : reach > 0.88 ? 1 : 0 // ganz über das andere gezogen
            onDoubleClicked: win.cut = 0.5
        }
        Rectangle {
            id: pill
            // Untereinander: über der Linie, darunter steht der Titel. Liegen mehrere quer, auf der Mitte des ersten, sonst verdeckt sie Knöpfe
            x: win.row ? (parent.width - width) / 2 : (parent.width / Math.max(1, win.half) - width) / 2
            y: win.row ? (parent.height / Math.max(1, win.order.length - win.half) - height) / 2 : 14 - height
            width: win.row ? 36 : 140; height: win.row ? 144 : 36; radius: 18
            color: "#F41E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
            Grid {
                anchors.centerIn: parent; columns: win.row ? 1 : 4; spacing: 2; horizontalItemAlignment: Grid.AlignHCenter; verticalItemAlignment: Grid.AlignVCenter
                IconButton { width: 34; height: 38; iconSize: 18; icon: "swap"; tip: qsTr("Seiten tauschen"); onClicked: { win.order = win.order.slice(win.half).concat(win.order.slice(0, win.half)); win.cut = 1 - win.cut; win.setPart("split", { ratio: win.cut }) } }
                Item { width: win.row ? 18 : 6; height: win.row ? 6 : 18 // Griff
                    Rectangle { anchors.centerIn: parent; width: win.row ? 14 : 3; height: win.row ? 3 : 14; radius: 1.5; color: Theme.colorTextTertiary } }
                IconButton { width: 34; height: 38; iconSize: 18; icon: win.row ? "below" : "beside"; tip: win.row ? qsTr("Untereinander legen") : qsTr("Nebeneinander legen"); onClicked: win.arrange(win.row ? "column" : "row") }
                IconButton { width: 34; height: 38; iconSize: 18; icon: "behind"; tip: qsTr("Hintereinander legen"); onClicked: win.arrange("behind") }
            }
        }
    }
    Item { // Reiter: antippen holt ein Notizbuch nach vorn, wischen zieht das vordere weg
        id: tab
        readonly property var shown: !win.piled ? [] : win.order.length > 2 ? win.order : win.stack.slice(1) // zu zweit reicht der Reiter des hinteren
        readonly property bool many: shown.length > 1
        readonly property real room: (width - (many ? 104 : 180) - 6 * (shown.length - 1)) / Math.max(1, shown.length)
        visible: win.piled; z: win.most + 2
        x: stage.x + (many ? 0 : win.peek.width); y: stage.y; width: stage.width - (win.order.length - 1) * win.peek.width; height: win.peek.height
        Row {
            x: tab.many ? 8 : (parent.width - width) / 2; anchors.verticalCenter: parent.verticalCenter; spacing: 6
            Repeater {
                model: tab.shown
                delegate: Rectangle {
                    id: lip
                    required property var modelData
                    readonly property bool front: modelData === win.pane
                    width: Math.min(tab.room, lt.implicitWidth + 74); height: 34; radius: 17
                    color: front ? "#F4285A5C" : tm.pressed ? "#F42B3C48" : "#F41E2B35"; border.width: 1; border.color: front || tm.containsMouse || tm.pressed ? Theme.colorAccent : Theme.colorEdgeLight
                    Accessible.role: Accessible.Button; Accessible.name: lt.text + ", " + (front ? qsTr("liegt vorn") : qsTr("Nach vorn holen"))
                    Icon { x: 14; anchors.verticalCenter: parent.verticalCenter; name: lip.front ? "pages" : "behind"; width: 18; height: 18; color: Theme.colorAccent }
                    Label { id: lt; x: 42; width: parent.width - 60; anchors.verticalCenter: parent.verticalCenter; elide: Text.ElideMiddle; font.weight: Font.DemiBold
                        readonly property var canvas: lip.modelData.canvas
                        text: lip.modelData.path ? library.title(lip.modelData.path) + (canvas.pageCount > 1 && !canvas.infinite ? "  " + (canvas.currentPage + 1) + "/" + canvas.pageCount : "") : "" }
                    MouseArea {
                        id: tm; anchors.fill: parent; anchors.margins: -3; hoverEnabled: true; preventStealing: true
                        property point from
                        property bool moved
                        onPressed: (m) => { sliding.stop(); win.slide = 0; from = mapToItem(stage, m.x, m.y); moved = false }
                        onPositionChanged: (m) => {
                            if (!pressed) return
                            const q = mapToItem(stage, m.x, m.y), dx = q.x - from.x, dy = q.y - from.y, d = Math.abs(dx) > Math.abs(dy) ? dx : Math.abs(dy)
                            if (!moved && Math.abs(d) < 10) return
                            if (!moved && !lip.front) win.lead(lip.modelData) // wer auf dem vorderen wischt, blättert zum nächsten
                            moved = true; win.slideTo = d < 0 ? -1 : 1
                            win.slide = Math.min(1, Math.abs(d) / Math.min(420, stage.width * 0.6))
                        }
                        onReleased: {
                            if (moved) return sliding.go(win.slide > 0.22)
                            if (lip.front) return
                            win.lead(lip.modelData); win.slideTo = 1; sliding.go(true)
                        }
                        onCanceled: sliding.go(false)
                    }
                }
            }
        }
        Row {
            anchors { right: parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
            IconButton { width: 38; height: 38; iconSize: 19; icon: "beside"; tip: qsTr("Nebeneinander legen"); onClicked: win.arrange("row") }
            IconButton { width: 38; height: 38; iconSize: 19; icon: "below"; tip: qsTr("Untereinander legen"); onClicked: win.arrange("column") }
        }
    }
    ParallelAnimation {
        id: enter
        NumberAnimation { target: one.visible ? one : view; property: "opacity"; from: 0; to: 1; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
        NumberAnimation { target: one.visible ? one : view; property: "scale"; from: 0.97; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
    }
    Sheet {
        id: offerSheet
        property var info: ({ pages: 1 })
        property int page: 1
        title: info.name || ""; cardWidth: 420
        Label { width: parent.width; wrapMode: Text.Wrap; text: qsTr("Wie soll die Datei ins Notizbuch?") }
        Row {
            visible: offerSheet.info.pages > 1; spacing: 12
            Label { text: qsTr("Seite fürs Blatt"); anchors.verticalCenter: parent.verticalCenter }
            NStepper { from: 1; to: offerSheet.info.pages || 1; value: offerSheet.page; onShownChanged: offerSheet.page = shown }
        }
        buttons: [
            TextButton { label: offerSheet.info.pages > 1 ? qsTr("%1 eigene Seiten").arg(offerSheet.info.pages) : qsTr("Als eigene Seite"); visible: !win.pane.canvas.infinite; onClicked: { offerSheet.close(); win.pane.insert(win.offered, true) } },
            TextButton { label: qsTr("Aufs Blatt"); main: true; onClicked: { offerSheet.close(); win.pane.insert(win.offered, false, offerSheet.page - 1) } }
        ]
    }
    Sheet { // Was kommt daneben?
        id: bookSheet
        property string dir
        property var list: []
        property bool here: false // ersetzt das Notizbuch dieser Seite
        title: here ? qsTr("Hier öffnen") : qsTr("Daneben öffnen"); cardWidth: 460
        onDirChanged: list = library.list(dir).filter(b => b.path !== pane.path)
        function start() { here = win.order.length >= win.most; dir = library.parentDir(pane.path); list = library.list(dir).filter(b => b.path !== pane.path); open() }
        function use(p) { close(); if (here) win.pane.open(p); else win.openBeside(p) }
        component Line: Rectangle {
            property string icon
            property string label
            property string sub
            property var book: null
            signal hit()
            width: parent ? parent.width : 0; height: 58; radius: Theme.radiusMd; color: lm.containsMouse ? Theme.colorStateHover : "transparent"
            Icon { visible: !parent.book; x: 14; anchors.verticalCenter: parent.verticalCenter; name: parent.icon; width: 24; height: 24; color: Theme.colorAccent }
            Rectangle { visible: !!parent.book; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 34; height: 46; radius: 4; color: parent.book ? parent.book.cover || "#2a9d8f" : "transparent"
                Rectangle { x: 4; y: 2; width: 28; height: 42; radius: 2; color: "#f7f8f7"; clip: true; Image { anchors.fill: parent; source: bookPreview(parent.parent.parent.book); fillMode: Image.PreserveAspectCrop; verticalAlignment: Image.AlignTop; sourceSize.width: 56; asynchronous: true } } }
            Column { x: 56; width: parent.width - 66; anchors.verticalCenter: parent.verticalCenter; spacing: 2; Label { width: parent.width; text: parent.parent.label } Label { width: parent.width; dim: true; visible: text !== ""; text: parent.parent.sub } }
            MouseArea { id: lm; anchors.fill: parent; hoverEnabled: true; onClicked: parent.hit() }
        }
        Chips {
            visible: win.split && win.order.length < win.most; width: parent.width
            model: [{ value: false, label: qsTr("Dazulegen") }, { value: true, label: qsTr("Dieses hier ersetzen") }]
            current: bookSheet.here; onPicked: (v) => bookSheet.here = v
        }
        Line { visible: !bookSheet.here; icon: "duplicate"; label: qsTr("Dieses Notizbuch noch einmal"); sub: qsTr("Andere Stelle, Änderungen sofort auf beiden Seiten"); onHit: bookSheet.use(win.pane.path) }
        ListView {
            width: parent.width; height: Math.min(contentHeight, 380); clip: true; boundsBehavior: Flickable.StopAtBounds
            model: bookSheet.list
            header: Line { visible: bookSheet.dir !== library.root; height: visible ? 58 : 0; icon: "back"; label: bookSheet.dir ? library.title(bookSheet.dir) : ""; sub: qsTr("Eine Ebene hoch"); onHit: bookSheet.dir = library.parentDir(bookSheet.dir) }
            delegate: Line {
                required property var modelData
                icon: "folder"; book: modelData.folder ? null : modelData; label: modelData.name
                sub: modelData.folder ? (modelData.count === 1 ? qsTr("1 Eintrag") : qsTr("%1 Einträge").arg(modelData.count)) : modelData.infinite ? "" : modelData.pages === 1 ? qsTr("1 Seite") : qsTr("%1 Seiten").arg(modelData.pages)
                onHit: if (modelData.folder) bookSheet.dir = modelData.path; else bookSheet.use(modelData.path)
            }
        }
        buttons: [ TextButton { label: qsTr("Abbrechen"); onClicked: bookSheet.close() } ]
    }
    function bookPreview(b) { return b && b.preview ? b.preview : "" }
    Rectangle { // Meldung und Exportfortschritt
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 24 + device.bottom }
        z: 300; readonly property bool exporting: library.exportProgress >= 0
        width: Math.min(parent.width - 40, tt.implicitWidth + (exporting ? 84 : 36)); height: 42; radius: 21; color: "#F41E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
        opacity: win.toast || exporting ? 1 : 0; visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } }
        Label { id: tt; anchors { left: parent.left; leftMargin: 18; verticalCenter: parent.verticalCenter } width: Math.min(implicitWidth, win.width - 90); text: parent.exporting ? qsTr("Exportiere … %1 %").arg(Math.round(library.exportProgress * 100)) : win.toast }
        IconButton { visible: parent.exporting; anchors { right: parent.right; rightMargin: 4; verticalCenter: parent.verticalCenter } icon: "close"; iconSize: 16; tip: qsTr("Export abbrechen"); onClicked: library.cancelExport() }
    }
}
