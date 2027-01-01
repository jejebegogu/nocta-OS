// Fenster des DM: Tabs oben, Inventar links, Map in der Mitte, Übersicht und Ebenen rechts
import QtQuick
import QtQuick.Window
import Nocta.Design
Window {
    id: win
    width: 1440; height: 860; minimumWidth: 1000; minimumHeight: 560
    visible: true; color: "transparent"
    readonly property var battle: board
    readonly property string fileName: board.file ? board.file.split("/").pop().replace(/\.battlemap$/i, "") : ""
    title: (fileName ? fileName + (board.dirty ? " • " : " ") + "– " : "") + "Battlemap"
    property alias stage: stage

    // ---- Werkzeuge ----
    property string tool: "select"
    onToolChanged: { laserOn = false; gridOpen = false; if (tool !== "select") board.planCancel() }
    property string brush: "round"
    property real brushSize: 2
    property var aoe: ({ shape: "circle", size: 5, width: 5, color: "#bfe9ff", name: "Moonbeam" })
    property real aoeRot: 0
    function setAoe(k, v) { const o = Object.assign({}, aoe); o[k] = v; if (k === "shape" || k === "size") if (/Moonbeam/.test(o.name)) o.name = ""; aoe = o }
    property int measure: 5
    property bool gridOpen
    property bool laserOn
    property point laserAt
    readonly property var picked: { const o = {}; for (const i of board.sel) o[i] = true; return o }

    // ---- Fernseher ----
    property bool partyOpen
    property bool partyOrder: true
    property bool curtain
    property var cam: ({ mode: "fit" })
    readonly property rect partySeen: tv.item ? tv.item.seen : Qt.rect(0, 0, 0, 0)
    function here(mode) { const s = stage.seen; return { mode: mode, x: s.x, y: s.y, w: s.width, h: s.height } }
    function setCam(mode) { cam = mode === "fit" ? { mode: mode } : mode === "still" && cam.mode === "fit" ? { mode: mode, x: 0, y: 0, w: board.map.w || 1, h: board.map.h || 1 } : mode === "still" ? Object.assign({}, cam, { mode: mode }) : here(mode); board.setUi("cam:" + board.live, cam) }
    function bringTv() { if (!board.cur) return; if (board.live !== board.cur) board.live = board.cur; cam = here("still"); board.setUi("cam:" + board.live, cam); toast(qsTr("Der Fernseher zeigt jetzt deinen Ausschnitt")) }
    Connections { target: stage; enabled: win.cam.mode === "follow" && board.live === board.cur; function onSeenChanged() { win.cam = win.here("follow") } }
    Connections { target: board; function onLiveChanged() { const c = board.ui("cam:" + board.live); win.cam = c && c.mode ? c : { mode: "fit" } } }
    function showLive() { board.live = board.cur }
    function screens() { const all = Qt.application.screens; return Array.from({ length: all.length }, (_, i) => all[i]) } // keine echte Liste
    function openParty(screen) {
        if (!board.live) showLive()
        partyOpen = true
        const s = screen || screens().find(x => x.name !== win.screen.name)
        if (s) { tv.item.screen = s; tv.item.x = s.virtualX; tv.item.y = s.virtualY; tv.item.showFullScreen() } else { tv.item.show(); toast(qsTr("Kein zweiter Bildschirm gefunden. Das Party-Fenster lässt sich verschieben, F11 macht es groß.")) }
    }
    Loader { id: tv; objectName: "tv"; active: win.partyOpen; sourceComponent: PartyWindow {} }
    onClosing: partyOpen = false

    // ---- Helfer für alle anderen Dateien ----
    readonly property bool typing: !!activeFocusItem && activeFocusItem.cursorPosition !== undefined
    readonly property bool blocked: dialog.visible || status.visible || xcf.visible || menuBox.visible
    function calm() { root.forceActiveFocus() }
    function toast(t) { note.text = t; noteT.interval = Math.max(2600, t.length * 65); noteT.restart() }
    function tip(it, t) { if (!it || !t || !it.visible) { tipBox.visible = false; return } const p = it.mapToItem(root, it.width / 2, it.height); tipText.text = t; tipBox.x = Math.max(6, Math.min(root.width - tipBox.width - 6, p.x - tipBox.width / 2)); tipBox.y = p.y + 8 + tipBox.height > root.height ? p.y - it.height - 8 - tipBox.height : p.y + 8; tipBox.visible = true }
    function menu(p, rows) { tipBox.visible = false; const q = root.mapFromItem(null, p.x, p.y); menuBox.open(q, rows) }
    function ask(o) { dialog.open(o) }
    function openStatus(ids) { if (board.focus.kind !== "tokens") board.inv = ids; status.ids = ids }
    function askCopies(id, name) { ask({ title: qsTr("%1 kopieren").arg(name), text: qsTr("Wie viele sollen es insgesamt sein? Jede Kopie bekommt eine Nummer und eigene HP."), input: "6", yes: qsTr("Kopieren"), f: n => board.copyToken(id, parseInt(n) || 0) }) }
    function askBlank() { ask({ title: qsTr("Leere Map"), text: qsTr("Breite und Höhe in Kästchen"), input: "30 x 20", yes: qsTr("Anlegen"), f: t => { const m = t.match(/(\d+)\D+(\d+)/); if (m) board.addBlank(+m[1], +m[2]); else toast(qsTr("Schreib es so: 30 x 20")) } }) }
    function itemLayers() { const l = []; for (let i = 0; i < board.layers.count; ++i) { const r = board.layers.at(i); if (r.kind === "items") l.push(r) } return l }
    function layerName(id) { const l = itemLayers().find(x => x.id === id); return l ? l.name : "" }
    function fogName() { board.layer; const id = board.fogLayer(); for (let i = 0; i < board.layers.count; ++i) { const r = board.layers.at(i); if (r.id === id) return r.name } return qsTr("Neue Ebene") }
    function goToken(id) { const s = stage.view.scene.pieces; for (let i = 0; i < s.count; ++i) { const p = s.at(i); if (p.token === id) { board.sel = [p.id]; stage.center(p.x, p.y); return } } board.inv = [id] }
    function endTurn() { const was = board.combat.round; board.nextTurn(); const o = board.combat.order[board.combat.at]; if (!o) return; const s = stage.view.scene.pieces; for (let i = 0; i < s.count; ++i) if (s.at(i).token === o.id) board.sel = [s.at(i).id]; if (board.combat.round !== was) toast(qsTr("Runde %1").arg(board.combat.round)) }

    // ---- Dateien ----
    readonly property var pictures: ["*.png", "*.jpg", "*.jpeg", "*.webp", "*.gif", "*.bmp", "*.svg"]
    property string pickFolder
    function chooseMap() { board.pick("map", qsTr("Map wählen"), pictures.concat(["*.xcf", "*.battlemap"]), true) }
    function chooseXcf() { board.pick("map", qsTr("GIMP-Datei wählen"), ["*.xcf"], false) }
    function chooseTokens(folder) { pickFolder = folder; board.pick("tokens", qsTr("Tokens wählen"), pictures, true) }
    function take(paths, as, folder) {
        const maps = paths.filter(p => /\.battlemap$/i.test(p)), gimp = paths.filter(p => /\.xcf$/i.test(p)), rest = paths.filter(p => !/\.(battlemap|xcf)$/i.test(p))
        if (maps.length) return guard(() => board.open(maps[0]))
        if (gimp.length) return xcf.open(gimp[0])
        if (!rest.length) return
        if (as === "tokens") board.addTokens(rest, folder || ""); else for (const p of rest) board.addMap(p)
    }
    function takeFiles(urls, as, folder) { take(urls.map(u => board.local(u)).filter(p => p), as, folder) }
    function guard(f) { // vor dem Wegwerfen fragen
        if (!board.dirty || (!board.maps.count && !board.inventory.count)) return f()
        ask({ title: qsTr("Erst speichern?"), text: qsTr("Der jetzige Stand ist noch nicht in einer Datei gespeichert."), yes: qsTr("Speichern"), f: () => { afterSave = f; save() }, no: { n: qsTr("Verwerfen"), f: f } })
    }
    property var afterSave: null
    function save(as) { if (board.file && !as) { if (board.save(board.file) && afterSave) { const f = afterSave; afterSave = null; f() } } else board.place(fileName || board.map.name || "Battlemap", "battlemap") }
    Connections { target: board
        function onPicked(tag, paths) { if (tag === "curtain") board.setCurtain(paths[0]); else win.take(paths, tag, win.pickFolder) }
        function onPlaced(path) { if (board.save(path) && win.afterSave) { const f = win.afterSave; win.afterSave = null; f() } }
        function onMessage(t) { win.toast(t) } }
    Component.onCompleted: { board.restore(); if (startFile) take([startFile], "map", ""); root.forceActiveFocus() }

    // ---- Tastatur ----
    readonly property bool keys: !typing && !blocked
    Repeater { model: [["V", "select"], ["H", "pan"], ["E", "reveal"], ["B", "hide"], ["A", "aoe"], ["W", "wall"], ["R", "room"], ["D", "door"], ["N", "pin"], ["L", "laser"], ["T", "laser"]]
        Item { required property var modelData; Shortcut { sequence: modelData[0]; enabled: win.keys; onActivated: win.tool = win.tool === modelData[1] && modelData[1] !== "select" ? "select" : modelData[1] } } }
    Shortcut { sequence: "G"; enabled: win.keys; onActivated: win.gridOpen = !win.gridOpen }
    Shortcut { sequence: "F"; enabled: win.keys; onActivated: stage.fit() }
    Shortcut { sequence: "P"; enabled: win.keys; onActivated: win.bringTv() }
    Shortcut { sequence: "X"; enabled: win.keys; onActivated: win.curtain = !win.curtain }
    Shortcut { sequences: ["Return", "Enter"]; enabled: win.keys && !!board.plan.active; onActivated: board.planCommit() }
    Shortcut { sequences: ["Shift+Return", "Shift+Enter"]; enabled: win.keys && board.combat.order.length > 0; onActivated: win.endTurn() }
    Repeater { model: [["Left", -1, 0], ["Right", 1, 0], ["Up", 0, -1], ["Down", 0, 1]]
        Item { required property var modelData; Shortcut { sequence: modelData[0]; enabled: win.keys && board.focus.kind === "tokens"; onActivated: board.planStep(modelData[1], modelData[2]) } } }
    Shortcut { sequence: "Backspace"; enabled: win.keys; onActivated: board.planCancel() }
    Shortcut { sequence: "Delete"; enabled: win.keys; onActivated: board.plan.active ? board.planBack() : board.removeSel() }
    Shortcut { sequences: ["+", "]"]; enabled: win.keys; onActivated: win.brushSize = Math.min(25, win.brushSize * 1.2) }
    Shortcut { sequences: ["-", "["]; enabled: win.keys; onActivated: win.brushSize = Math.max(0.25, win.brushSize / 1.2) }
    Shortcut { sequence: "Escape"; enabled: !win.typing; onActivated: { if (menuBox.visible) menuBox.close(); else if (status.visible) status.ids = []; else if (xcf.visible) xcf.close(); else if (board.plan.active) board.planCancel(); else if (win.tool !== "select") win.tool = "select"; else if (inventory.groupEdit) inventory.groupEdit = ""; else { board.sel = []; board.inv = [] } } }
    Shortcut { sequence: "Ctrl+Z"; enabled: !win.typing; onActivated: board.undo() }
    Shortcut { sequences: ["Ctrl+Shift+Z", "Ctrl+Y"]; enabled: !win.typing; onActivated: board.redo() }
    Shortcut { sequence: "Ctrl+S"; onActivated: { win.calm(); win.save() } }
    Shortcut { sequence: "Ctrl+Shift+S"; onActivated: { win.calm(); win.save(true) } }
    Shortcut { sequence: "Ctrl+O"; onActivated: win.openFile() }
    Shortcut { sequence: "Ctrl+A"; enabled: win.keys; onActivated: board.selectIn(-1e6, -1e6, 2e6, 2e6, false) }
    Repeater { model: 10; Item { required property int index; Shortcut { sequence: String(index); enabled: win.keys && board.focus.kind === "tokens"; onActivated: side.type(String(index)) } } }
    function openFile() { guard(() => board.pick("map", qsTr("Battlemap öffnen"), ["*.battlemap"], false)) }

    // ---- Token aus dem Inventar ziehen ----
    property var dragTokens: []
    property point dragAt
    property string dropFolder
    readonly property var dragRow: { if (dragTokens.length) for (let i = 0; i < board.inventory.count; ++i) { const r = board.inventory.at(i); if (r.id === dragTokens[0]) return r } return null }
    function dragMove(p) { dragAt = root.mapFromItem(null, p.x, p.y); dropFolder = dragAt.x < left.width ? inventory.folderAt(p.x, p.y) : "" }
    function dragDrop(p) {
        const ids = dragTokens, f = dropFolder, q = stage.mapFromItem(null, p.x, p.y); dragTokens = []; dropFolder = ""
        if (q.x >= 0 && q.y >= 0 && q.x < stage.width && q.y < stage.height) { const m = stage.toMap(q.x, q.y); board.dropOnMap(ids, m.x, m.y) } else if (f) board.toFolder(ids, f)
    }

    Item {
        id: root
        anchors.fill: parent; focus: true
        Keys.onPressed: e => { if (e.key === Qt.Key_Space && !e.isAutoRepeat) { stage.spacing = true; e.accepted = true } }
        Keys.onReleased: e => { if (e.key === Qt.Key_Space && !e.isAutoRepeat) stage.spacing = false }
        onActiveFocusChanged: if (!activeFocus) stage.spacing = false

        Item { // Kopfzeile mit Tabs; nur der DM sieht sie
            id: head; width: parent.width; height: 50
            IconBtn { id: file; x: 10; anchors.verticalCenter: parent.verticalCenter; size: 34; name: "menu"; tip: qsTr("Datei"); onHit: win.menu(mapToItem(null, 0, 38), [{ n: qsTr("Neu"), g: "plus", f: () => win.guard(() => board.newFile()) }, { n: qsTr("Öffnen …   Strg+O"), g: "folder", f: () => win.openFile() }, { n: qsTr("Speichern   Strg+S"), g: "check", f: () => win.save() }, { n: qsTr("Speichern unter …"), g: "copy", f: () => win.save(true) }, { sep: true }, { n: qsTr("GIMP-Datei einlesen …"), g: "layers", f: () => win.chooseXcf() }, { n: qsTr("Leere Map …"), g: "grid", f: () => win.askBlank() }, { sep: true }, { n: qsTr("Bild für den verdeckten Fernseher …"), g: "moon", f: () => board.pick("curtain", qsTr("Bild wählen"), win.pictures, false) }, board.curtainImg ? { n: qsTr("Wieder einfach schwarz"), g: "x", f: () => board.setCurtain("") } : null].filter(x => x)) }
            ListView { id: tabs; anchors { left: file.right; leftMargin: 8; right: acts.left; rightMargin: 10; verticalCenter: parent.verticalCenter } height: 36; orientation: ListView.Horizontal; spacing: 4; clip: true; model: board.maps; boundsBehavior: Flickable.StopAtBounds
                footer: Item { width: 44; height: 36; IconBtn { x: 6; y: 2; size: 32; name: "plus"; tip: qsTr("Map hinzufügen (PNG, JPG, GIF, WebP, GIMP)"); onHit: win.chooseMap() } }
                delegate: Rectangle { id: tab; required property var row; width: Math.min(220, tn.implicitWidth + 72); height: 36; radius: Theme.radiusMd; color: row.cur ? Qt.alpha(Theme.colorAccent, 0.2) : tm.containsMouse ? "#1cffffff" : "#0effffff"
                    MouseArea { id: tm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton; cursorShape: Qt.PointingHandCursor
                        onClicked: e => { win.calm(); if (e.button === Qt.LeftButton) board.cur = tab.row.id; else win.menu(mapToItem(null, e.x, e.y), [{ n: qsTr("Der Party zeigen"), g: "tv", f: () => { board.cur = tab.row.id; win.showLive() } }, { n: qsTr("Umbenennen …"), g: "select", f: () => tab.rename() }, { sep: true }, { n: qsTr("Map löschen"), g: "trash", danger: true, f: () => board.removeMap(tab.row.id) }]) }
                        onDoubleClicked: tab.rename() }
                    function rename() { win.ask({ title: qsTr("Map umbenennen"), input: row.name, yes: qsTr("Umbenennen"), f: n => board.renameMap(row.id, n) }) }
                    IconBtn { x: 4; y: 5; size: 26; name: "tv"; tint: tab.row.live ? "#b9a0ff" : Theme.colorTextDisabled; tip: tab.row.live ? qsTr("Diese Map ist am Fernseher") : qsTr("Der Party diese Map zeigen"); onHit: { board.live = tab.row.id } }
                    Txt { id: tn; x: 33; height: parent.height; width: parent.width - 62; elide: Text.ElideRight; text: tab.row.name; font.weight: tab.row.cur ? Font.DemiBold : Font.Normal; color: tab.row.cur ? Theme.colorTextPrimary : Theme.colorTextSecondary }
                    IconBtn { visible: tm.containsMouse || tab.row.cur; anchors { right: parent.right; rightMargin: 4 } y: 7; size: 22; name: "x"; tip: qsTr("Map löschen (Strg+Z holt sie zurück)"); onHit: board.removeMap(tab.row.id) } } }
            Row { id: acts; anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter } spacing: 6
                IconBtn { anchors.verticalCenter: parent.verticalCenter; size: 32; name: "undo"; enabled: board.canUndo; tip: qsTr("Rückgängig (Strg+Z)"); onHit: board.undo() }
                IconBtn { anchors.verticalCenter: parent.verticalCenter; size: 32; name: "redo"; enabled: board.canRedo; tip: qsTr("Wiederholen (Strg+Umschalt+Z)"); onHit: board.redo() }
                Btn { anchors.verticalCenter: parent.verticalCenter; glyph: "moon"; text: qsTr("Long Rest"); tip: qsTr("Alle mit Party-Flagge auf volle HP, Temp HP weg"); onHit: { const n = board.longRest(); win.toast(n ? qsTr("Ausgeschlafen: %1 wieder auf vollen HP").arg(n) : qsTr("Noch niemand da. Gib dem Ordner deiner Helden die Party-Flagge und den Tokens HP.")) } }
                Btn { anchors.verticalCenter: parent.verticalCenter; on: win.curtain; glyph: win.curtain ? "noeye" : "eye"; text: win.curtain ? qsTr("TV ist schwarz") : qsTr("TV schwarz"); tip: qsTr("Fernseher sofort verdecken (X)"); onHit: win.curtain = !win.curtain }
                Btn { anchors.verticalCenter: parent.verticalCenter; kind: "primary"; glyph: "tv"; text: !win.partyOpen ? qsTr("Party-Fenster") : board.live !== board.cur ? qsTr("Diese Map zeigen") : qsTr("Party sieht zu"); tip: win.partyOpen ? qsTr("Rechts daneben schließen oder Bildschirm wechseln") : qsTr("Öffnet die Ansicht für den Fernseher"); onHit: { if (!win.partyOpen) win.openParty(); else if (board.live !== board.cur) win.showLive() } }
                IconBtn { visible: win.partyOpen || Qt.application.screens.length > 1; anchors.verticalCenter: parent.verticalCenter; name: "down"; tip: qsTr("Bildschirm wählen"); onHit: win.menu(mapToItem(null, -220, 34), win.screens().map(s => ({ n: s.name + "  " + s.width + "×" + s.height, g: "tv", f: () => win.openParty(s) })).concat([{ n: qsTr("Als Fenster"), g: "rect", f: () => { win.partyOpen = true; if (!board.live) win.showLive(); tv.item.showNormal() } }, { sep: true }, { n: qsTr("Party-Fenster schließen"), g: "x", f: () => win.partyOpen = false }])) } } }

        Rectangle { id: left; y: head.height; width: 272; height: parent.height - y; color: Qt.rgba(0, 0, 0, 0.16); Inventory { id: inventory; anchors { fill: parent; margins: 10; bottomMargin: 0 } } }
        Rectangle { id: right; anchors.right: parent.right; y: head.height; width: 276; height: parent.height - y; color: Qt.rgba(0, 0, 0, 0.16); SidePanel { id: panel; anchors { fill: parent; margins: 10; bottomMargin: 0 } } }
        QtObject { id: side; function type(d) { panel.type(d) } }
        Stage { id: stage; anchors { left: left.right; right: right.left; top: head.bottom; bottom: parent.bottom }
            ToolBar { visible: stage.view.some; anchors.horizontalCenter: parent.horizontalCenter; y: 8 }
            Initiative { anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 14 } most: stage.width - 24 }
            DropArea { anchors.fill: parent; onDropped: d => { if (!d.hasUrls) return; d.accept(); if (!stage.view.some) return win.takeFiles(d.urls, "map"); const urls = d.urls.slice(), p = stage.toMap(d.x, d.y)
                if (urls.some(u => /\.(xcf|battlemap)$/i.test(String(u)))) return win.takeFiles(urls, "map")
                win.menu(stage.mapToItem(null, d.x, d.y), [{ n: qsTr("Als Token hier hinlegen"), g: "tomap", f: () => { win.takeFiles(urls, "tokens", ""); board.dropOnMap(board.inv, p.x, p.y) } }, { n: qsTr("Als neue Map"), g: "grid", f: () => win.takeFiles(urls, "map") }]) } } }

        Item { visible: !!win.dragRow; x: win.dragAt.x; y: win.dragAt.y; z: 60
            Image { x: -28; y: -28; width: 56; height: 56; opacity: 0.85; source: win.dragRow ? "image://token/" + win.dragRow.img + "?" + (win.dragRow.round ? "r" : "") : ""; sourceSize: Qt.size(128, 128); fillMode: Image.PreserveAspectFit }
            Rectangle { visible: win.dragTokens.length > 1; x: 14; y: 12; width: 24; height: 24; radius: 12; color: Theme.colorAccent; Txt { anchors.centerIn: parent; text: win.dragTokens.length; font { pixelSize: 12; weight: Font.Bold } color: Theme.colorTextOnAccent } } }

        StatusSheet { id: status; z: 70 }
        XcfSheet { id: xcf; z: 70 }
        Ask { id: dialog; z: 80 }
        Menu { id: menuBox; z: 90 }
        Card { id: noteBox; enabled: false; property alias text: note.text; z: 95; visible: opacity > 0; opacity: noteT.running ? 1 : 0; Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } } anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 100 } width: note.width + 36; height: note.height + 20; radius: 19
            Txt { id: note; anchors.centerIn: parent; width: Math.min(560, implicitWidth); wrapMode: Text.Wrap; horizontalAlignment: Text.AlignHCenter } Timer { id: noteT } }
        Rectangle { id: tipBox; visible: false; z: 99; width: tipText.width + 20; height: tipText.height + 12; radius: Theme.radiusSm; color: "#f51a2832"; border { width: 1; color: Theme.colorBorderStrong } Txt { id: tipText; x: 10; y: 6; width: Math.min(280, implicitWidth); wrapMode: Text.Wrap; font.pixelSize: 12; color: Theme.colorTextSecondary } }
    }
}
