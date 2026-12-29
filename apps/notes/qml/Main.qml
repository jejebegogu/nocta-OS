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
    title: editor.path ? library.title(editor.path) + " – " + appName : appName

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
        lasso: { rect: false }, laser: { trail: true, seconds: 1.5, color: "#ff463c" },
        bar: { position: "top", at: 0.5, order: ["gel", "fountain", "ballpoint", "fineliner", "highlighter", "eraser", "lasso", "text", "note", "image", "ruler", "geo", "laser", "hand"], hidden: [] },
        wheel: [{ tool: "gel", color: "#1f3a93", width: 0.6 }, { tool: "gel", color: "#c0392b", width: 0.6 }, { tool: "highlighter", color: "#ffe14d", width: 5 }, { tool: "eraser", width: 4 },
            { tool: "lasso" }, { tool: "fountain", color: "#1c2733", width: 0.8 }, { tool: "highlighter", color: "#7fe3ff", width: 5 }, { tool: "fineliner", color: "#1c2733", width: 0.4 }]
    })
    property var cfg: merge(defaults, earlier(library.loadSettings() || {}))
    property string previous: ""
    readonly property var sheet: editor.canvas // das Blatt, für das Glas darüber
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
    function setText(o) { if ("fill" in o) setPart("note", { fill: o.fill }); else setPart("text", o); editor.canvas.styleText(o) }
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
        editor.insert(file, true)
    }
    function openBook(p) { if (editor.open(p)) { editor.visible = true; view.visible = false; enter.restart() } }

    Connections {
        target: library
        function onPicked(tag, paths) {
            if (tag === "insert") win.offer(paths[0])
            else if (tag === "import") win.importBook(paths[0])
            else if (tag === "create") view.useFile(paths[0])
            else if (tag === "export") editor.runExport(paths[0])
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
        if (keep.running) library.saveSettings(cfg); if (editor.path) editor.leave()
    }

    Backdrop { visible: device.android; anchors.fill: parent } // am Laptop scheint hier das Glas des Compositors durch
    // Was frei bleibt neben Statusleiste, Kamera, Gestenleiste und Tastatur
    Item { id: stage; anchors { fill: parent; leftMargin: device.left; topMargin: device.top; rightMargin: device.right; bottomMargin: Math.max(device.bottom, device.keyboard) } }
    readonly property bool narrow: stage.width < 600 // Handy hochkant
    // Zurück-Geste: erst Offenes schließen, dann eine Ebene hoch, am Ende geht die App nur in den Hintergrund
    function goBack() { if (editor.visible) editor.goBack(); else if (!view.goBack()) device.toBack() }
    Connections {
        target: Qt.application
        enabled: device.android // danach darf Android die App jederzeit beenden
        function onStateChanged() { if (Qt.application.state === Qt.ApplicationActive) return; if (editor.path) editor.canvas.saveNow(); library.saveSettings(win.cfg) }
    }
    LibraryView { id: view; anchors.fill: stage; app: win; onOpenBook: (p) => win.openBook(p) }
    Editor { id: editor; anchors.fill: stage; app: win; visible: false; onClosed: { visible = false; view.visible = true; view.reload(); enter.restart() } }
    ParallelAnimation {
        id: enter
        NumberAnimation { target: editor.visible ? editor : view; property: "opacity"; from: 0; to: 1; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
        NumberAnimation { target: editor.visible ? editor : view; property: "scale"; from: 0.97; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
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
            TextButton { label: offerSheet.info.pages > 1 ? qsTr("%1 eigene Seiten").arg(offerSheet.info.pages) : qsTr("Als eigene Seite"); visible: !editor.canvas.infinite; onClicked: { offerSheet.close(); editor.insert(win.offered, true) } },
            TextButton { label: qsTr("Aufs Blatt"); main: true; onClicked: { offerSheet.close(); editor.insert(win.offered, false, offerSheet.page - 1) } }
        ]
    }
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
