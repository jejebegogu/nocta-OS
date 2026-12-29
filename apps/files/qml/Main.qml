// Dateien: Seitenleiste mit Orten, Werkzeugleiste (Verlauf, Pfad, Suche), Rasteransicht.
// Alle Aktionen wirken echt auf das Dateisystem (fs), Löschen nur in den Papierkorb.
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Qt.labs.folderlistmodel
import Nocta.Design
import Nocta.Files 1.0
import "Selection.js" as Selection

Window {
    id: win
    width: 980; height: 620
    minimumWidth: 640; minimumHeight: 400
    visible: true
    title: fs.nameOf(dir) + qsTr(" – Dateien")
    color: "transparent"

    property string dir: startDir
    property var back: []
    property var fwd: []
    property var selected: ({})          // Pfad → true
    property int selCount: 0
    property string anchorPath: ""
    property string renaming: ""
    property string message: ""
    readonly property var places: fs.places()
    // Angeheftete Ordner (D-164). Andere Fenster und GTK-Programme ändern sie auch, deshalb immer mal nachsehen;
    // nur bei echten Änderungen setzen, sonst entstünden die Zeilen unter der Maus neu.
    property var pins: fs.pins()
    property int pinDrag: -1             // gezogene Zeile, pinTo: wo sie landet, pinOut: neben der Leiste
    property int pinTo: -1
    property bool pinOut: false
    property var freshPins: []           // eben angeheftet: Zeile erscheint animiert
    onActiveChanged: { loadPins(); if (active) model.rereadOpened() }
    onDrivesChanged: loadPins()
    function loadPins() {
        if (pinDrag >= 0) return
        const now = fs.pins()
        if (JSON.stringify(now) !== JSON.stringify(pins)) pins = now
    }
    function pinFolders(paths) {
        const ps = fs.pinnable(paths); if (!ps.length) return
        if (!fs.pin(ps)) { say(qsTr("Konnte nicht angeheftet werden")); return }
        freshPins = ps; loadPins(); freshPins = []
        say(ps.length === 1 ? qsTr("„%1“ angeheftet").arg(fs.nameOf(ps[0])) : qsTr("%1 Ordner angeheftet").arg(ps.length))
    }
    function unpinFolders(ps) {
        const ok = fs.unpin(ps); loadPins()
        say(!ok ? qsTr("Konnte nicht gelöst werden") : ps.length === 1 ? qsTr("„%1“ gelöst").arg(fs.nameOf(ps[0])) : qsTr("%1 Ordner gelöst").arg(ps.length))
    }
    // Menüeintrag für Ordner im Raster: anheften, oder lösen, wenn schon alle angeheftet sind
    function pinItem(paths) {
        if (fs.pinnable(paths).length) return [{ label: qsTr("An Seitenleiste anheften"), on: true, act: () => win.pinFolders(paths) }]
        const mine = paths.filter(p => pins.some(q => q.path === p))
        return mine.length && mine.length === paths.length ? [{ label: qsTr("Von Seitenleiste lösen"), on: true, act: () => win.unpinFolders(mine) }] : []
    }
    // Sobald ein Ordner ins Fenster gezogen wird, zeigt die Seitenleiste „Hier anheften“. Zwischen zwei
    // Ablagezielen ist kurz keines getroffen, deshalb verschwindet die Zeile verzögert.
    property int hotDrops: 0
    property bool pinHint: false
    onHotDropsChanged: if (hotDrops > 0) hintOff.stop(); else hintOff.restart()
    Timer { id: hintOff; interval: 200; onTriggered: win.pinHint = false }

    // Laufwerke (USB-Sticks, Windows-Partition): alle 3 s neu, damit eingesteckte Sticks erscheinen
    readonly property var drives: fs.drives
    Timer { interval: 3000; running: true; repeat: true; onTriggered: { fs.refreshDrives(); win.loadPins() } }
    // Einhängen und Auswerfen laufen im Hintergrund, die Passwortfrage darf offen bleiben
    property string openWhenMounted: "" // Gerät, dessen Ordner sich öffnen soll …
    property string openFrom: ""        // … falls man noch hier ist
    property var removable: ({})
    function openDrive(d) {
        if (d.mounted) { go(d.path); return }
        openWhenMounted = d.device; openFrom = dir
        fs.mount(d.device)
    }
    function ejectDrive(d) {
        if (dir === d.path || dir.startsWith(d.path + "/")) go(fs.home())
        removable[d.device] = d.removable
        fs.eject(d.device, d.removable)
    }
    Connections {
        target: fs
        function onMounted(device, path, error) {
            const follow = win.openWhenMounted === device && win.dir === win.openFrom
            if (win.openWhenMounted === device) win.openWhenMounted = ""
            if (error) win.sayError(error); else if (follow && path) win.go(path); else win.say(qsTr("Laufwerk ist bereit"))
        }
        function onEjected(device, error) {
            if (error) win.sayError(error); else win.say(win.removable[device] ? qsTr("Kann jetzt entfernt werden") : qsTr("Ausgehängt"))
        }
    }

    // Richtung des Ordnerwechsels für die Animation: +1 hinein (aus der Kachel heraus zoomen),
    // -1 hinaus (zurückzoomen), 0 seitwärts (Seitenleiste, Pfad). navFrom: Kachelmitte im Raster.
    property int navDir: 0
    property point navFrom: Qt.point(-1, -1)
    property double navAt: 0
    function go(p, keepHistory, how) {
        if (p === dir) return
        navDir = how !== undefined ? how : (p.startsWith(dir === "/" ? "/" : dir + "/") ? 1 : (dir.startsWith(p === "/" ? "/" : p + "/") ? -1 : 0))
        if (navDir !== 1 || how === undefined) navFrom = Qt.point(-1, -1)
        navAt = Date.now(); restore.stop()
        if (!keepHistory) { back = back.concat([dir]); fwd = [] }
        dir = p; if (!keepHistory) fs.noteOpened(p)
        clearSel(); model.clearFilter(); search.text = ""; renaming = ""
    }
    function goBack() { if (back.length) { fwd = fwd.concat([dir]); const p = back[back.length - 1]; back = back.slice(0, -1); go(p, true) } }
    function goFwd() { if (fwd.length) { back = back.concat([dir]); const p = fwd[fwd.length - 1]; fwd = fwd.slice(0, -1); go(p, true) } }
    // Tabs (D-226): Ein Tab ist nur, was man sich merken muss, um ihn wieder zu zeigen. Raster, Modell und
    // Kopieraufträge gibt es einmal je Fenster.
    ListModel { id: tabModel; Component.onCompleted: append({ tid: 0, dir: win.dir }) }
    property int tab: 0
    property int nextTab: 1
    property var tabStates: ({})         // tid → gemerkter Stand der Tabs im Hintergrund
    property real wantY: -1              // Rollstand, sobald der Ordner gelesen ist
    onDirChanged: if (tabModel.count) tabModel.setProperty(tab, "dir", dir)
    function keepTab() {
        tabStates[tabModel.get(tab).tid] = { back: back, fwd: fwd, selected: selected, anchor: anchorPath, y: grid.contentY - grid.originY, text: search.text, type: model.type, age: model.age }
    }
    function showTab(i) { if (i !== tab && i >= 0 && i < tabModel.count) { keepTab(); loadTab(i) } }
    function loadTab(i) {
        const t = tabModel.get(i), st = tabStates[t.tid] || { back: [], fwd: [], selected: {}, anchor: "", y: 0, text: "", type: "", age: "" }
        let d = t.dir
        while (d !== "/" && fs.kind(d) !== "folder") d = fs.parentOf(d) // inzwischen gelöscht oder ausgeworfen
        renaming = ""; navDir = 0; navFrom = Qt.point(-1, -1); navAt = Date.now()
        tab = i; back = st.back; fwd = st.fwd; dir = d
        search.text = st.text; model.type = st.type; model.age = st.age
        grid.currentIndex = -1; setSelection(st.selected); anchorPath = st.anchor
        wantY = st.y; restore.restart()
        grid.forceActiveFocus()
    }
    // Der Ordner wird nebenher gelesen: warten, bis genug Kacheln da sind
    Timer {
        id: restore; interval: 16; repeat: true
        property int tries: 0
        onRunningChanged: tries = 0
        onTriggered: {
            const room = Math.max(0, grid.contentHeight - grid.height)
            if (folder.status !== FolderListModel.Ready || (room < win.wantY && ++tries < 30)) return
            grid.contentY = grid.originY + Math.min(win.wantY, room); stop()
        }
    }
    function newTab(p, front) {
        const at = front ? tab + 1 : tabModel.count
        tabModel.insert(at, { tid: nextTab++, dir: p })
        if (front) { keepTab(); loadTab(at) }
    }
    function closeTab(i) {
        if (tabModel.count < 2) { close(); return }
        const tid = tabModel.get(i).tid
        if (i === tab) { const to = i < tabModel.count - 1 ? i + 1 : i - 1; keepTab(); loadTab(to) }
        delete tabStates[tid]
        const now = tabModel.get(tab).tid
        tabModel.remove(i)
        for (let k = 0; k < tabModel.count; k++) if (tabModel.get(k).tid === now) tab = k
    }
    function moveTab(from, to) {
        tabModel.move(from, to, 1)
        tab = tab === from ? to : from < tab && to >= tab ? tab - 1 : from > tab && to <= tab ? tab + 1 : tab
    }
    function clearSel() { selected = ({}); selCount = 0 }
    function select(p, add) {
        const s = add ? Object.assign({}, selected) : ({})
        if (add && s[p]) delete s[p]; else s[p] = true
        selected = s; selCount = Object.keys(s).length; anchorPath = p
    }
    function setSelection(s) {
        const ps = Object.keys(s)
        selected = s; selCount = ps.length
        if (!s[anchorPath]) anchorPath = ps.length ? ps[0] : ""
    }
    function selectTo(index, add) { setSelection(Selection.range(model, anchorPath, index, add ? selected : {})) }
    function selPaths() { return Object.keys(selected) }
    function activate(p, isDir, from) { if (isDir) { if (from) navFrom = from; go(p, false, 1) } else if (!fs.open(p)) openDialog.open([p]) }
    function runFile(p) { if (!openWith.run(p)) say(qsTr("Konnte nicht ausgeführt werden")) }
    Connections { target: fs; function onNotice(text) { win.say(text) } }
    function say(t) { message = t; msgTimer.interval = 3500; msgTimer.restart() }
    function sayError(t) { say(t); msgTimer.interval = 9000 } // Zeit zum Lesen
    Connections { target: copier; function onFinished(text, ok, made) {
        win.loadPins(); if (ok) win.say(text); else win.sayError(text)
        if (made.length && made.every(p => fs.parentOf(p) === win.dir)) { const s = {}; for (const p of made) s[p] = true; win.setSelection(s) }
    } }
    // Mitten im Kopieren nicht verschwinden: Der Rest würde fehlen
    onClosing: (e) => { if (copier.active) { e.accepted = false; sayError(qsTr("Hier läuft noch etwas. Zum Schließen erst abbrechen.")) } }
    function doTrash() {
        const ps = selPaths(); if (!ps.length) return
        say(fs.trash(ps) ? (ps.length === 1 ? qsTr("In den Papierkorb verschoben") : ps.length + qsTr(" Objekte in den Papierkorb verschoben")) : qsTr("Konnte nicht in den Papierkorb verschieben"))
        clearSel(); grid.currentIndex = -1
    }
    // Ohne Auswahl: der offene Ordner
    function showProperties() { propsDialog.open(selCount ? selPaths() : [dir]) }
    function doPaste() {
        const clip = transfer.clipboard()
        if (!clip.paths.length) { say(qsTr("Keine Dateien in der Zwischenablage")); return }
        copier.start(clip.paths, dir, clip.move)
        if (clip.move) transfer.clearClipboard()
    }
    function doCopy(move) {
        const ps = selPaths(); if (!ps.length) return
        transfer.copy(ps, move)
        say((ps.length === 1 ? qsTr("„") + fs.nameOf(ps[0]) + qsTr("“") : ps.length + qsTr(" Objekte")) + (move ? qsTr(" ausgeschnitten") : qsTr(" kopiert")))
    }
    // Abgelegte Dateien nach dest verschieben oder kopieren (bzw. in den Papierkorb)
    readonly property string trashDir: { const t = places.find(p => p.glyph === "trash"); return t ? t.path : "" }
    function doDrop(e, dest) {
        const ps = transfer.localPaths(e.urls)
        if (!ps.length) { say(qsTr("Hier lassen sich nur Dateien ablegen")); e.accepted = false; return }
        const toTrash = dest === trashDir && dest !== ""
        const move = toTrash || transfer.dropMoves(ps, dest)
        e.accept(move ? Qt.MoveAction : Qt.CopyAction)
        // Verschieben an denselben Ort: nichts zu tun
        const todo = move ? ps.filter(p => fs.parentOf(p) !== dest) : ps
        if (!todo.length) return
        // Erst dem anderen Programm antworten, dann kopieren
        Qt.callLater(() => {
            if (toTrash) {
                say(fs.trash(todo) ? qsTr("In den Papierkorb verschoben") : qsTr("Konnte nicht in den Papierkorb verschieben"))
            } else {
                copier.start(todo, dest, move)
            }
            clearSel(); grid.currentIndex = -1
        })
    }
    // Ablageziel für einen Ordner. Bleibt man mit den Dateien darüber stehen, öffnet er sich.
    component FileDrop: DropArea {
        id: fd
        property string dest: ""
        property bool springs: true
        property var spring: null        // statt in den Ordner zu gehen, etwa den Tab wechseln
        property bool pins: false        // statt abzulegen in der Seitenleiste anheften
        readonly property bool hot: containsDrag
        property bool counted: false
        function count(on) { if (on !== counted) { counted = on; win.hotDrops += on ? 1 : -1 } }
        onContainsDragChanged: count(containsDrag)
        Component.onDestruction: count(false)
        anchors.fill: parent
        enabled: dest !== "" || pins
        keys: ["text/uri-list"]
        // Ein Ordner nimmt sich nicht selbst auf
        onEntered: (e) => {
            const ps = transfer.localPaths(e.urls)
            win.pinHint = fs.pinnable(ps).length > 0
            if (pins ? !win.pinHint : ps.includes(dest)) e.accepted = false
        }
        onDropped: (e) => {
            if (!pins) { win.doDrop(e, dest); return }
            const ps = transfer.localPaths(e.urls)
            e.accept(Qt.CopyAction) // Der Ordner bleibt, wo er ist
            Qt.callLater(() => win.pinFolders(ps))
        }
        Timer { interval: 1200; running: fd.hot && fd.springs && !fd.pins && fd.dest !== win.dir; onTriggered: fd.spring ? fd.spring() : win.go(fd.dest) }
        Rectangle {
            anchors.fill: parent; radius: parent.radius || Theme.radiusMd
            visible: fd.hot && !fd.pins; color: Qt.rgba(0.37, 0.91, 0.82, 0.16)
            border.width: 1.5; border.color: Theme.colorAccent
        }
    }
    function newFolder() { const p = fs.makeFolder(dir); if (p) { select(p, false); renaming = p } else say(qsTr("Ordner konnte nicht angelegt werden")) }

    Timer { id: msgTimer; interval: 3500; onTriggered: win.message = "" }

    FolderListModel {
        id: folder
        folder: "file://" + win.dir
        showDirsFirst: true
        showHidden: hiddenToggle.on
        sortCaseSensitive: false
        caseSensitive: false
    }
    // Sortiert und filtert, was im Ordner liegt (D-201). Was der Filter verbirgt, bleibt nie ausgewählt
    FileView {
        id: model
        files: folder; dir: win.dir
        onFilterChanged: { if (!text && search.text) search.text = ""; win.clearSel(); grid.currentIndex = -1 }
    }

    Shortcut { sequence: "Alt+Left"; onActivated: win.goBack() }
    Shortcut { sequence: "Alt+Right"; onActivated: win.goFwd() }
    Shortcut { sequence: "Alt+Up"; onActivated: win.go(fs.parentOf(win.dir)) }
    Shortcut { sequence: "Ctrl+T"; onActivated: win.newTab(win.dir, true) }
    Shortcut { sequence: "Ctrl+W"; onActivated: win.closeTab(win.tab) }
    Shortcut { sequences: ["Ctrl+Tab", "Ctrl+PgDown"]; onActivated: win.showTab((win.tab + 1) % tabModel.count) }
    Shortcut { sequences: ["Ctrl+Shift+Tab", "Ctrl+Shift+Backtab", "Ctrl+PgUp"]; onActivated: win.showTab((win.tab + tabModel.count - 1) % tabModel.count) }
    Shortcut { sequence: "Ctrl+L"; onActivated: search.forceActiveFocus() }
    Shortcut { sequence: "Ctrl+F"; onActivated: search.forceActiveFocus() }
    Shortcut { sequence: "Ctrl+H"; onActivated: hiddenToggle.on = !hiddenToggle.on }
    Shortcut { sequence: "Ctrl+Shift+N"; onActivated: win.newFolder() }
    Shortcut { sequences: ["Alt+Return", "Alt+Enter"]; enabled: !propsDialog.visible && !openDialog.visible; onActivated: win.showProperties() }
    Shortcut { sequence: "Ctrl+Q"; onActivated: win.close() }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // Seitenleiste
        Rectangle {
            Layout.fillHeight: true; Layout.preferredWidth: 212
            color: Qt.rgba(0, 0, 0, 0.14)
            Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.colorDivider }
            FileDrop { id: pinDrop; pins: true } // überall neben den Orten
            Flickable {
                id: sideView
                anchors.fill: parent; clip: contentHeight > height
                contentHeight: side.implicitHeight + 2 * Theme.spacingMd
                interactive: contentHeight > height; boundsBehavior: Flickable.StopAtBounds
            Column {
                id: side
                x: Theme.spacingMd; y: Theme.spacingMd; width: sideView.width - 2 * Theme.spacingMd
                spacing: 2
                Text {
                    text: qsTr("Orte"); color: Theme.colorTextTertiary; leftPadding: Theme.spacingSm; bottomPadding: Theme.spacingXs; topPadding: Theme.spacingXs
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
                    font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
                }
                Repeater {
                    model: win.places
                    delegate: Rectangle {
                        required property var modelData
                        readonly property bool sel: win.dir === modelData.path
                        width: parent.width; height: 32; radius: Theme.radiusMd
                        color: sel ? Theme.colorStateSelected : (pm.containsMouse ? Theme.colorStateHover : "transparent")
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        border.width: sel ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                        NGlyph { id: pg; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 16; height: 16; name: modelData.glyph; color: sel ? Theme.colorAccent : Theme.colorTextSecondary }
                        Text {
                            anchors.left: pg.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                            text: modelData.name; elide: Text.ElideRight
                            color: sel ? Theme.colorTextPrimary : Theme.colorTextSecondary
                            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: sel ? Font.DemiBold : Font.Medium
                        }
                        MouseArea { id: pm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.MiddleButton
                            onClicked: (m) => m.button === Qt.MiddleButton ? win.newTab(modelData.path, false) : win.go(modelData.path) }
                        FileDrop { dest: modelData.path }
                    }
                }
                Text {
                    visible: win.pins.length > 0 || win.pinHint
                    text: qsTr("Angeheftet"); color: Theme.colorTextTertiary; leftPadding: Theme.spacingSm; bottomPadding: Theme.spacingXs; topPadding: Theme.spacingMd
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
                    font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
                }
                Item {
                    id: pinList
                    visible: win.pins.length > 0
                    width: parent.width; height: win.pins.length * 34 - 2
                    z: win.pinDrag >= 0 ? 1 : 0
                    Repeater {
                        model: win.pins
                        delegate: Rectangle {
                            id: pin
                            required property var modelData
                            required property int index
                            readonly property bool sel: win.dir === modelData.path
                            readonly property bool held: win.pinDrag === index
                            property real heldY: 0
                            // Beim Ziehen rücken die anderen Zeilen zur Seite
                            readonly property int slot: {
                                if (win.pinDrag < 0) return index
                                const i = index - (index > win.pinDrag ? 1 : 0)
                                return i + (!win.pinOut && i >= win.pinTo ? 1 : 0)
                            }
                            y: held ? heldY : slot * 34
                            Behavior on y { enabled: win.pinDrag >= 0 && !pin.held; NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            z: held ? 1 : 0
                            scale: held ? 1.03 : 1
                            opacity: held && win.pinOut ? 0.4 : 1
                            Behavior on scale { NumberAnimation { duration: Theme.durationHover } }
                            Behavior on opacity { enabled: pin.held; NumberAnimation { duration: Theme.durationHover } }
                            Component.onCompleted: if (win.freshPins.includes(modelData.path)) pinIn.start()
                            ParallelAnimation {
                                id: pinIn
                                NumberAnimation { target: pin; property: "scale"; from: 0.8; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
                                NumberAnimation { target: pin; property: "opacity"; from: 0; to: 1; duration: Theme.durationNormal }
                            }
                            width: pinList.width; height: 32; radius: Theme.radiusMd
                            color: sel ? Theme.colorStateSelected : (pim.containsMouse || held ? Theme.colorStateHover : "transparent")
                            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            border.width: sel || held ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                            NGlyph { id: pig; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 16; height: 16; name: modelData.glyph; color: sel ? Theme.colorAccent : Theme.colorTextSecondary }
                            Text {
                                anchors.left: pig.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                                text: modelData.name; elide: Text.ElideRight
                                color: sel ? Theme.colorTextPrimary : Theme.colorTextSecondary
                                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: sel ? Font.DemiBold : Font.Medium
                            }
                            MouseArea {
                                id: pim; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
                                Accessible.role: Accessible.Button; Accessible.name: qsTr("Öffnen: ") + modelData.name
                                // Ziehen sortiert um, neben der Leiste loslassen löst. Der Finger blättert.
                                property point grip
                                property bool armed: false
                                property bool finger: false
                                preventStealing: armed
                                function drop() { win.pinDrag = -1; win.pinOut = false }
                                function menuAt(m) {
                                    const path = modelData.path
                                    menu.show(mapToItem(win.contentItem, m.x, m.y), [
                                        { label: qsTr("Öffnen"), on: true, act: () => win.go(path) },
                                        { label: qsTr("In neuem Tab öffnen"), on: true, act: () => win.newTab(path, false) },
                                        { label: qsTr("Von Seitenleiste lösen"), on: true, act: () => win.unpinFolders([path]) }
                                    ])
                                }
                                onPressed: (m) => {
                                    finger = m.source === Qt.MouseEventSynthesizedByQt
                                    armed = m.button === Qt.LeftButton && !finger
                                    grip = Qt.point(m.x, m.y)
                                }
                                onPositionChanged: (m) => {
                                    if (!armed || (!pin.held && Math.hypot(m.x - grip.x, m.y - grip.y) < Qt.styleHints.startDragDistance)) return
                                    const p = mapToItem(pinList, m.x, m.y), last = win.pins.length - 1
                                    pin.heldY = Math.max(-10, Math.min(p.y - grip.y, last * 34 + 10))
                                    win.pinTo = Math.max(0, Math.min(Math.round((p.y - grip.y) / 34), last))
                                    win.pinOut = p.x > pinList.width + 40
                                    win.pinDrag = pin.index
                                }
                                onReleased: {
                                    armed = false
                                    if (!pin.held) return
                                    const path = modelData.path, to = win.pinTo, out = win.pinOut
                                    const rest = win.pins.filter(q => q.path !== path)
                                    const same = to === pin.index
                                    // Erst nach dem Mausereignis: Danach gibt es diese Zeile nicht mehr
                                    Qt.callLater(() => {
                                        drop()
                                        if (out) win.unpinFolders([path])
                                        else if (!same) { if (!fs.pin([path], to < rest.length ? rest[to].path : "")) win.say(qsTr("Konnte nicht angeheftet werden")); win.loadPins() }
                                    })
                                }
                                onCanceled: { armed = false; if (pin.held) drop() }
                                onClicked: (m) => {
                                    if (m.button === Qt.RightButton) menuAt(m)
                                    else if (m.button === Qt.MiddleButton) win.newTab(modelData.path, false)
                                    else if (!pin.held) win.go(modelData.path)
                                }
                                onPressAndHold: (m) => { if (finger) menuAt(m) } // Finger: lange drücken = Rechtsklick (D-101)
                            }
                            FileDrop { dest: modelData.path }
                        }
                    }
                }
                Rectangle { // Ablageziel, solange ein Ordner gezogen wird
                    visible: win.pinHint
                    width: parent.width; height: 32; radius: Theme.radiusMd
                    color: Qt.rgba(0.37, 0.91, 0.82, pinDrop.hot ? 0.2 : 0.06)
                    border.width: pinDrop.hot ? 1.5 : 1; border.color: pinDrop.hot ? Theme.colorAccent : Qt.rgba(0.37, 0.91, 0.82, 0.4)
                    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                    NGlyph { id: phg; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 16; height: 16; name: "pin"; color: Theme.colorAccent }
                    Text {
                        anchors.left: phg.right; anchors.leftMargin: 10; anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Hier anheften"); color: Theme.colorTextPrimary
                        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
                    }
                }
                Text {
                    visible: win.drives.length > 0
                    text: qsTr("Laufwerke"); color: Theme.colorTextTertiary; leftPadding: Theme.spacingSm; bottomPadding: Theme.spacingXs; topPadding: Theme.spacingMd
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold
                    font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
                }
                Repeater {
                    model: win.drives
                    delegate: Rectangle {
                        required property var modelData
                        readonly property bool sel: modelData.mounted && win.dir === modelData.path
                        readonly property bool busy: fs.busyDrives.includes(modelData.device)
                        Rectangle { // arbeitet: Ring mit wanderndem Punkt statt Symbol
                            visible: parent.busy; x: 11; anchors.verticalCenter: parent.verticalCenter; width: 14; height: 14; radius: 7
                            color: "transparent"; border.width: 1.5; border.color: Theme.colorEdgeLight
                            Rectangle { x: 5; y: -1; width: 4; height: 4; radius: 2; color: Theme.colorAccent }
                            RotationAnimation on rotation { running: parent !== null && visible; from: 0; to: 360; duration: 900; loops: Animation.Infinite }
                        }
                        width: parent.width; height: 32; radius: Theme.radiusMd
                        color: sel ? Theme.colorStateSelected : (dm.containsMouse ? Theme.colorStateHover : "transparent")
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        border.width: sel ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                        NGlyph { id: dg; visible: !busy; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 16; height: 16; name: "drive"; color: sel ? Theme.colorAccent : Theme.colorTextSecondary; opacity: modelData.mounted ? 1 : 0.6 }
                        Text {
                            anchors.left: dg.right; anchors.leftMargin: 10; anchors.right: ej.left; anchors.rightMargin: 4; anchors.verticalCenter: parent.verticalCenter
                            text: !busy ? modelData.name : modelData.mounted ? qsTr("Wird ausgeworfen …") : qsTr("Wird geöffnet …"); elide: Text.ElideRight
                            color: sel ? Theme.colorTextPrimary : Theme.colorTextSecondary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: sel ? Font.DemiBold : Font.Medium
                        }
                        MouseArea { id: dm; anchors.fill: parent; hoverEnabled: true; onClicked: win.openDrive(modelData)
                            Accessible.role: Accessible.Button; Accessible.name: (modelData.mounted ? qsTr("Öffnen: ") : qsTr("Einhängen: ")) + modelData.name }
                        FileDrop { dest: modelData.mounted ? modelData.path : "" }
                        // Auswerfen (nur eingehängt)
                        Rectangle {
                            id: ej
                            visible: modelData.mounted && !busy
                            anchors.right: parent.right; anchors.rightMargin: 4; anchors.verticalCenter: parent.verticalCenter
                            width: visible ? 24 : 0; height: 24; radius: Theme.radiusSm
                            color: em.containsMouse ? Theme.colorStateHover : "transparent"
                            NGlyph { anchors.centerIn: parent; width: 14; height: 14; name: "up"; color: Theme.colorTextSecondary }
                            MouseArea { id: em; anchors.fill: parent; hoverEnabled: true; onClicked: win.ejectDrive(modelData)
                                Accessible.role: Accessible.Button; Accessible.name: qsTr("Auswerfen: ") + modelData.name }
                        }
                    }
                }
            }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true; Layout.fillHeight: true
            spacing: 0

            TabStrip {
                tabs: tabModel; current: win.tab
                drop: Component { FileDrop {} }
                onPicked: (i) => win.showTab(i)
                onClosed: (i) => win.closeTab(i)
                onAdded: win.newTab(win.dir, true)
                onMoved: (from, to) => win.moveTab(from, to)
            }

            // Werkzeugleiste
            Item {
                Layout.fillWidth: true; Layout.preferredHeight: 52
                RowLayout {
                    anchors.fill: parent; anchors.leftMargin: Theme.spacingMd; anchors.rightMargin: Theme.spacingMd
                    spacing: 4
                    Repeater {
                        model: [
                            { g: "back", on: win.back.length > 0, act: function () { win.goBack() }, tip: qsTr("Zurück") },
                            { g: "forward", on: win.fwd.length > 0, act: function () { win.goFwd() }, tip: qsTr("Vor") },
                            { g: "up", on: win.dir !== "/", act: function () { win.go(fs.parentOf(win.dir)) }, tip: qsTr("Übergeordneter Ordner") }
                        ]
                        delegate: Rectangle {
                            required property var modelData
                            width: 30; height: 30; radius: Theme.radiusMd
                            color: bm.containsMouse && modelData.on ? Theme.colorStateHover : "transparent"
                            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            opacity: modelData.on ? 1 : 0.35
                            Accessible.role: Accessible.Button; Accessible.name: modelData.tip
                            NGlyph { anchors.centerIn: parent; width: 18; height: 18; name: modelData.g; color: Theme.colorTextPrimary }
                            MouseArea { id: bm; anchors.fill: parent; hoverEnabled: true; enabled: modelData.on; onClicked: modelData.act() }
                        }
                    }
                    // Pfad als Brotkrumen
                    Flickable {
                        Layout.fillWidth: true; Layout.preferredHeight: 30; Layout.leftMargin: 6
                        contentWidth: crumbs.width; clip: true
                        flickableDirection: Flickable.HorizontalFlick
                        contentX: Math.max(0, contentWidth - width)
                        Row {
                            id: crumbs
                            height: 30; spacing: 0
                            Repeater {
                                model: {
                                    const parts = win.dir === "/" ? [""] : win.dir.split("/")
                                    const out = []
                                    for (let i = 0; i < parts.length; i++) out.push({ name: i === 0 ? qsTr("Dateisystem") : parts[i], path: i === 0 ? "/" : parts.slice(0, i + 1).join("/") })
                                    const h = fs.home()
                                    const hi = out.findIndex(c => c.path === h)
                                    return hi >= 0 ? [{ name: qsTr("Persönlicher Ordner"), path: h }].concat(out.slice(hi + 1)) : out
                                }
                                delegate: Row {
                                    required property var modelData
                                    required property int index
                                    height: 30
                                    NGlyph { visible: index > 0; name: "forward"; width: 12; height: 12; anchors.verticalCenter: parent.verticalCenter; color: Theme.colorTextTertiary }
                                    Rectangle {
                                        readonly property bool last: modelData.path === win.dir
                                        width: ct.implicitWidth + 16; height: 26; radius: 13; anchors.verticalCenter: parent.verticalCenter
                                        color: last ? Qt.rgba(1, 1, 1, 0.08) : (cm.containsMouse ? Theme.colorStateHover : "transparent")
                                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                                        Text {
                                            id: ct; anchors.centerIn: parent; text: modelData.name
                                            color: parent.last ? Theme.colorTextPrimary : Theme.colorTextSecondary
                                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: parent.last ? Font.DemiBold : Font.Medium
                                        }
                                        MouseArea { id: cm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.MiddleButton
                            onClicked: (m) => m.button === Qt.MiddleButton ? win.newTab(modelData.path, false) : win.go(modelData.path) }
                                        FileDrop { dest: modelData.path }
                                    }
                                }
                            }
                        }
                    }
                    // Suche
                    Rectangle {
                        Layout.preferredWidth: 200; Layout.preferredHeight: 30; radius: 15
                        color: Theme.colorSurfaceSunken; opacity: 0.9
                        border.width: search.activeFocus ? 1.5 : 1; border.color: search.activeFocus ? Theme.colorFocusRing : Theme.colorBorder
                        MouseArea { anchors.fill: parent; cursorShape: Qt.IBeamCursor; onClicked: search.forceActiveFocus() }
                        NGlyph { id: sg; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 14; height: 14; name: "search"; color: Theme.colorTextTertiary }
                        TextInput {
                            id: search
                            anchors.left: sg.right; anchors.leftMargin: 8; anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                            color: Theme.colorTextPrimary; selectionColor: Theme.colorStateSelected; clip: true
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                            Accessible.name: qsTr("In diesem Ordner suchen")
                            onTextChanged: model.text = text.trim()
                            Keys.onEscapePressed: { text = ""; grid.forceActiveFocus() }
                            Keys.onDownPressed: grid.forceActiveFocus()
                            Text { visible: !parent.text; text: qsTr("Name enthält …"); color: Theme.colorTextTertiary; font: parent.font }
                        }
                    }
                    ListButton { view: model }
                    ViewButton { id: viewButton; view: model; wide: win.width > 860; onClicked: viewPanel.open(viewButton) }
                    // Neuer Ordner
                    Rectangle {
                        width: 30; height: 30; radius: Theme.radiusMd
                        color: nm.containsMouse ? Theme.colorStateHover : "transparent"
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Accessible.role: Accessible.Button; Accessible.name: qsTr("Neuer Ordner")
                        NGlyph { anchors.centerIn: parent; width: 18; height: 18; name: "plus"; color: Theme.colorTextPrimary }
                        MouseArea { id: nm; anchors.fill: parent; hoverEnabled: true; onClicked: win.newFolder() }
                    }
                }
                Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.colorDivider }
            }

            FilterBar { view: model }
            ListHeader { id: listHead; view: model }

            // Raster
            GridView {
                id: grid
                Layout.fillWidth: true; Layout.fillHeight: true
                Layout.margins: Theme.spacingSm
                clip: true; focus: true
                model: model
                readonly property bool rows: model.list
                cellWidth: rows ? Math.max(1, width) : 112; cellHeight: rows ? 34 : 112
                onRowsChanged: if (currentIndex >= 0) Qt.callLater(() => positionViewAtIndex(currentIndex, GridView.Contain)); else Qt.callLater(positionViewAtBeginning)
                keyNavigationEnabled: true
                highlightFollowsCurrentItem: false
                currentIndex: -1
                // Ordnerwechsel (DESIGN.md: schnell hinein, weich hinaus; nur Transform und Deckkraft,
                // damit es auch mit Software-Rendering flüssig bleibt):
                // hinein → der neue Inhalt wächst aus der geöffneten Kachel, hinaus → er sinkt von
                // etwas größer zurück, seitwärts → kurzes Einblenden mit kleinem Versatz.
                // Dazu erscheinen die Kacheln gestaffelt (siehe Delegate).
                property string shownDir: win.dir
                onShownDirChanged: {
                    const o = win.navFrom.x >= 0 ? win.navFrom : Qt.point(width / 2, height / 3)
                    dirScale.origin.x = o.x; dirScale.origin.y = o.y
                    dirScale.xScale = dirScale.yScale = win.navDir > 0 ? 0.86 : win.navDir < 0 ? 1.08 : 1
                    dirShift.x = win.navDir === 0 ? 14 : 0
                    dirIn.restart()
                }
                transform: [Scale { id: dirScale }, Translate { id: dirShift }]
                ParallelAnimation {
                    id: dirIn
                    NumberAnimation { target: grid; property: "opacity"; from: 0; to: 1; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                    NumberAnimation { target: dirScale; properties: "xScale,yScale"; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: win.navDir > 0 ? Theme.easeSpring : Theme.easeOut }
                    NumberAnimation { target: dirShift; property: "x"; to: 0; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                }
                // neue/entfernte Dateien gleiten an ihren Platz
                displaced: Transition { NumberAnimation { properties: "x,y"; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                Accessible.role: Accessible.List; Accessible.name: qsTr("Dateien in ") + fs.nameOf(win.dir)
                // Pfeiltasten wählen die Kachel aus, mit Umschalt alles bis dorthin. Ein Klick hat schon
                // selbst ausgewählt und setzt nur die Stelle (point), sonst ginge Strg+Klick verloren.
                // Auch beim Umsortieren wandert die Stelle nur mit.
                property bool keyed: false
                property bool extending: false
                function point(i) { keyed = false; currentIndex = i }
                function pick(i, mods) {
                    if (mods & Qt.ShiftModifier) win.selectTo(i, mods & Qt.ControlModifier)
                    else win.select(model.get(i, "filePath"), mods & Qt.ControlModifier)
                    point(i)
                }
                onCurrentIndexChanged: {
                    if (currentIndex < 0 || !keyed) return
                    if (extending) win.selectTo(currentIndex, false)
                    else if (!(win.selCount === 1 && win.selected[model.get(currentIndex, "filePath")])) win.select(model.get(currentIndex, "filePath"), false)
                }

                Keys.onReturnPressed: if (currentIndex >= 0) {
                    const it = itemAtIndex(currentIndex)
                    win.activate(model.get(currentIndex, "filePath"), model.get(currentIndex, "fileIsDir"), it ? it.mapToItem(grid, it.width / 2, it.height / 2) : undefined)
                }
                Keys.onPressed: (e) => {
                    keyed = [Qt.Key_Left, Qt.Key_Right, Qt.Key_Up, Qt.Key_Down].includes(e.key)
                    extending = !!(e.modifiers & Qt.ShiftModifier)
                    if (e.key === Qt.Key_Backspace) { win.go(fs.parentOf(win.dir)); e.accepted = true }
                    else if (e.key === Qt.Key_Delete) { win.doTrash(); e.accepted = true }
                    else if (e.key === Qt.Key_F2 && win.selCount === 1) { win.renaming = win.selPaths()[0]; e.accepted = true }
                    else if (e.key === Qt.Key_Escape && band.active) { band.cancel(); e.accepted = true }
                    else if (e.key === Qt.Key_Escape) { win.clearSel(); currentIndex = -1; e.accepted = true }
                    else if (e.modifiers & Qt.ControlModifier) {
                        if (e.key === Qt.Key_C || e.key === Qt.Key_X) { win.doCopy(e.key === Qt.Key_X); e.accepted = true }
                        else if (e.key === Qt.Key_V) { win.doPaste(); e.accepted = true }
                        else if (e.key === Qt.Key_A) { const s = {}; for (let i = 0; i < model.count; i++) s[model.get(i, "filePath")] = true; win.selected = s; win.selCount = model.count; e.accepted = true }
                    }
                }

                FileDrop { // Ablegen zwischen den Kacheln: in den offenen Ordner
                    id: hereDrop
                    z: -1; dest: win.dir; springs: false
                    // Am oberen und unteren Rand läuft die Ansicht mit
                    property real edge: containsDrag ? (drag.y < 48 ? -1 : drag.y > height - 48 ? 1 : 0) : 0
                    Timer {
                        interval: 16; repeat: true; running: hereDrop.edge !== 0
                        onTriggered: grid.contentY = Math.max(grid.originY, Math.min(grid.contentY + hereDrop.edge * 8, grid.originY + Math.max(0, grid.contentHeight - grid.height)))
                    }
                }

                SelectionBand { // Ziehen im Leeren: Auswahlrahmen, Klick: Auswahl aufheben, Rechtsklick: Ordnermenü
                    id: band
                    view: grid; files: model; selection: win.selected
                    acceptedButtons: Qt.LeftButton | Qt.RightButton
                    onPicked: (s) => win.setSelection(s)
                    onDoubleClicked: (m) => { const i = rowAt(m); if (i >= 0) win.activate(model.get(i, "filePath"), model.get(i, "fileIsDir")) }
                    onClicked: (m) => {
                        if (dragged) return
                        grid.forceActiveFocus(); win.renaming = ""
                        const row = rowAt(m)
                        if (row >= 0) { grid.pick(row, m.modifiers); return }
                        if (m.button === Qt.LeftButton && m.modifiers & (Qt.ControlModifier | Qt.ShiftModifier)) return // knapp daneben: Auswahl behalten
                        win.clearSel(); grid.currentIndex = -1
                        if (m.button === Qt.RightButton) menu.openAt(mapToItem(win.contentItem, m.x, m.y), "")
                    }
                    // Finger: lange drücken = Rechtsklick (D-101)
                    // (onPressAndHold nennt als Quelle immer Qt, die echte steht nur im Drücken)
                    onPressAndHold: (m) => { if (finger) { win.clearSel(); menu.openAt(mapToItem(win.contentItem, m.x, m.y), "") } }
                }
                Connections { target: win; function onDirChanged() { band.cancel(); win.clearSel() } }

                delegate: Item {
                    id: cell
                    required property string filePath
                    required property string fileName
                    required property string fileSuffix
                    required property bool fileIsDir
                    required property int index
                    readonly property bool sel: !!win.selected[filePath]
                    required property var fileModified
                    required property var fileSize
                    width: grid.cellWidth; height: grid.cellHeight
                    // Liste: Neben dem Namen losziehen heißt Auswahlrahmen, wie im Leeren zwischen den Kacheln
                    function beside(m) { return grid.rows && m.button === Qt.LeftButton && m.source !== Qt.MouseEventSynthesizedByQt && m.x > label.x + Math.min(label.implicitWidth, label.width) + 8 }
                    // Voller Name: allein ausgewählt oder kurz draufgehalten. Unten am Rand rückt die Kachel hoch.
                    readonly property bool open: (sel && win.selCount === 1 || lingers) && win.renaming !== filePath
                    property bool lingers: false
                    Timer { interval: 600; running: dm.containsMouse && !dm.pressed && !cell.lingers; onTriggered: cell.lingers = true }
                    readonly property real full: open && !grid.rows ? Math.max(height, label.y + label.implicitHeight + 10) : height
                    z: open && full > height ? 2 : 0
                    // Gestaffeltes Erscheinen direkt nach einem Ordnerwechsel (beim Scrollen nicht)
                    property real appear: 1
                    opacity: appear
                    transform: Translate { y: (1 - cell.appear) * 10 + (cell.full > cell.height ? Math.min(0, grid.contentY + grid.height - cell.y - cell.full) : 0) }
                    Component.onCompleted: if (Date.now() - win.navAt < 250) { appear = 0; appearAnim.start() }
                    SequentialAnimation {
                        id: appearAnim
                        PauseAnimation { duration: Math.max(0, Math.min(cell.index, 20)) * 14 }
                        NumberAnimation { target: cell; property: "appear"; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                    }
                    // Hover: Symbol schwebt leicht an (DESIGN.md: schweben statt aufhellen)
                    property real lift: grid.rows ? 0 : dm.pressed ? 0.4 : dm.containsMouse ? 1 : 0
                    Behavior on lift { NumberAnimation { duration: dm.containsMouse ? Theme.durationHover : Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Rectangle { // deckend, solange der Name über die Nachbarn ragt
                        visible: cell.full > cell.height; anchors.fill: tile; radius: tile.radius; color: "#F21E2B35"
                    }
                    Rectangle {
                        id: tile
                        x: grid.rows ? 0 : 4; y: grid.rows ? 1 : 4; width: parent.width - 2 * x; height: cell.full - 2 * y; radius: grid.rows ? Theme.radiusSm : Theme.radiusLg
                        color: cell.sel ? Theme.colorStateSelected : (dm.containsMouse ? Theme.colorStateHover : "transparent")
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        border.width: cell.sel ? 1 : 0; border.color: Qt.rgba(0.37, 0.91, 0.82, 0.35)
                    }
                    // Weicher Schatten unter dem schwebenden Symbol
                    Rectangle {
                        anchors.horizontalCenter: fi.horizontalCenter; y: fi.y + fi.height - 6 + 4 * cell.lift
                        width: 34 + 6 * cell.lift; height: 8; radius: 4
                        color: Qt.rgba(0, 0, 0, 0.22 * cell.lift)
                        visible: cell.lift > 0.01
                    }
                    FileThumb {
                        id: fi; width: grid.rows ? 24 : 52; height: width
                        box: grid.rows ? Qt.size(28, 24) : Qt.size(92, 60)
                        x: grid.rows ? 10 : (cell.width - width) / 2; y: grid.rows ? 5 : 12 - 3 * cell.lift
                        scale: 1 + 0.05 * cell.lift
                        path: cell.filePath; changed: cell.fileModified
                        kind: fs.kind(cell.filePath); ext: cell.fileIsDir ? "" : cell.fileSuffix
                    }
                    FileName {
                        id: label
                        visible: win.renaming !== cell.filePath
                        row: grid.rows
                        x: row ? listHead.nameX : 7; y: row ? (cell.height - height) / 2 : 70 - 3 * cell.lift
                        width: !row ? cell.width - 14 : cell.spread ? cell.width - x - 10 : listHead.nameW
                        text: cell.fileName; open: cell.open; strong: cell.sel
                        color: cell.fileName.startsWith(".") ? Theme.colorTextTertiary : Theme.colorTextPrimary
                    }
                    Rectangle { // Umbenennen direkt im Raster
                        visible: win.renaming === cell.filePath
                        x: grid.rows ? listHead.nameX - 7 : 4; y: grid.rows ? 5 : 68
                        width: grid.rows ? listHead.nameW : parent.width - 8; height: 24; radius: 6
                        color: Theme.colorSurfaceSunken; border.width: 1.5; border.color: Theme.colorFocusRing
                        TextInput {
                            id: ren
                            anchors.fill: parent; anchors.leftMargin: 6; anchors.rightMargin: 6
                            verticalAlignment: TextInput.AlignVCenter; horizontalAlignment: grid.rows ? TextInput.AlignLeft : TextInput.AlignHCenter; clip: true
                            color: Theme.colorTextPrimary; selectionColor: Theme.colorStateSelected; selectByMouse: true
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                            function begin() { text = cell.fileName; forceActiveFocus(); select(0, cell.fileIsDir || cell.fileName.lastIndexOf(".") <= 0 ? text.length : cell.fileName.lastIndexOf(".")) }
                            onVisibleChanged: if (visible) begin()
                            Component.onCompleted: if (visible) Qt.callLater(begin) // neuer Ordner: Zelle entsteht erst nach dem Anlegen
                            Keys.onReturnPressed: { const p = fs.rename(cell.filePath, text); if (!p) win.say(qsTr("Name ist vergeben oder ungültig")); else win.select(p, false); win.renaming = ""; grid.forceActiveFocus() }
                            Keys.onEscapePressed: { win.renaming = ""; grid.forceActiveFocus() }
                        }
                    }
                    FileDrop { dest: cell.fileIsDir ? cell.filePath : ""; anchors.margins: grid.rows ? 1 : 4 }
                    FileColumns {
                        visible: grid.rows && !cell.spread; anchors.fill: parent; view: model; head: listHead
                        path: visible ? cell.filePath : ""; changed: cell.fileModified; isDir: cell.fileIsDir; bytes: cell.fileSize
                    }
                    // Ein langer Name bekommt beim Auswählen oder Draufhalten die ganze Zeile
                    readonly property bool spread: grid.rows && open && label.implicitWidth > listHead.nameW
                    MouseArea {
                        id: dm; anchors.fill: tile; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
                        onContainsMouseChanged: if (!containsMouse) cell.lingers = false
                        // zwischen den Kacheln beginnt der Auswahlrahmen
                        // Mit der Maus losziehen heißt Datei ziehen, mit dem Finger blättern
                        property point grip
                        property bool armed: false
                        property bool finger: false
                        preventStealing: armed
                        onPressed: (m) => {
                            if (cell.beside(m)) { m.accepted = false; return } // weiter an den Auswahlrahmen
                            finger = m.source === Qt.MouseEventSynthesizedByQt
                            armed = m.button === Qt.LeftButton && !finger && win.renaming !== cell.filePath
                            if (!armed) return
                            grip = Qt.point(m.x, m.y)
                        }
                        onReleased: armed = false
                        onCanceled: armed = false
                        onPositionChanged: (m) => {
                            if (!armed || Math.hypot(m.x - grip.x, m.y - grip.y) < Qt.styleHints.startDragDistance) return
                            armed = false
                            if (!cell.sel) win.select(cell.filePath, false)
                            transfer.startDrag(win.selPaths(), fi.toDataURL(), fi.width)
                        }
                        onClicked: (m) => {
                            grid.forceActiveFocus()
                            if (m.button === Qt.MiddleButton) { if (cell.fileIsDir) win.newTab(cell.filePath, false); return }
                            if (m.button === Qt.RightButton) { if (!cell.sel) win.select(cell.filePath, false); menu.openAt(mapToItem(win.contentItem, m.x, m.y), cell.filePath); return }
                            grid.pick(cell.index, m.modifiers)
                        }
                        // Finger: lange drücken = Rechtsklick (D-101)
                        onPressAndHold: (m) => {
                            if (!finger) return
                            if (!cell.sel) win.select(cell.filePath, false)
                            menu.openAt(mapToItem(win.contentItem, m.x, m.y), cell.filePath)
                        }
                        onDoubleClicked: (m) => { if (m.button === Qt.LeftButton) win.activate(cell.filePath, cell.fileIsDir, cell.mapToItem(grid, cell.width / 2, cell.height / 2)) }
                    }
                }

                Column { // leerer Ordner / keine Treffer
                    visible: folder.status === FolderListModel.Ready && model.count === 0
                    anchors.centerIn: parent; spacing: 6
                    FileIcon { anchors.horizontalCenter: parent.horizontalCenter; kind: "folder"; opacity: 0.5 }
                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: model.filtered && model.total ? qsTr("Der Filter verbirgt alles in diesem Ordner") : qsTr("Dieser Ordner ist leer")
                        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                    }
                }
            }

            // Kopieren und Verschieben: Fortschritt mit Abbrechen
            Item {
                id: copyBar
                // Kleines ist sofort fertig, dafür nichts aufblitzen lassen
                property bool shown: false
                Timer { interval: 350; running: copier.active && !copyBar.shown; onTriggered: copyBar.shown = true }
                Connections { target: copier; function onChanged() { if (!copier.active) copyBar.shown = false } }
                readonly property real part: copier.total > 0 ? Math.min(1, copier.done / copier.total) : 0
                Layout.fillWidth: true; Layout.preferredHeight: shown ? 54 : 0
                Behavior on Layout.preferredHeight { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                clip: true; visible: Layout.preferredHeight > 0
                Accessible.role: Accessible.ProgressBar; Accessible.name: copyText.text
                Rectangle { width: parent.width; height: 1; color: Theme.colorDivider }
                Text {
                    id: copyText
                    x: Theme.spacingLg; y: 11; width: copyBytes.x - x - 12; elide: Text.ElideMiddle
                    text: copier.flushing ? qsTr("Wird fertig geschrieben …")
                        : copier.verb + copier.name
                    color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.Medium
                }
                Text {
                    id: copyBytes
                    anchors.right: copyStop.left; anchors.rightMargin: 12; y: 11
                    text: (copier.total > 0 ? fs.humanBytes(copier.done) + qsTr(" von ") + fs.humanBytes(copier.total) : "")
                        + (copier.waiting ? " · " + copier.waiting + qsTr(" in der Warteschlange") : "")
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                }
                Rectangle {
                    x: Theme.spacingLg; y: 35; width: copyStop.x - x - 12; height: 5; radius: 2.5
                    color: Qt.rgba(1, 1, 1, 0.10)
                    Rectangle {
                        width: Math.max(height, parent.width * copyBar.part); height: parent.height; radius: 2.5; color: Theme.colorAccent
                        Behavior on width { NumberAnimation { duration: 120 } }
                    }
                }
                Rectangle {
                    id: copyStop
                    anchors.right: parent.right; anchors.rightMargin: Theme.spacingLg; y: 13
                    width: stopText.implicitWidth + 24; height: 28; radius: Theme.radiusMd
                    color: stopMouse.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06)
                    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    border.width: 1; border.color: Theme.colorEdgeLightSoft
                    Accessible.role: Accessible.Button; Accessible.name: stopText.text
                    Text { id: stopText; anchors.centerIn: parent; text: qsTr("Abbrechen"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.Medium }
                    MouseArea { id: stopMouse; anchors.fill: parent; hoverEnabled: true; onClicked: copier.cancel() }
                }
            }

            // Statusleiste
            Item {
                Layout.fillWidth: true; Layout.preferredHeight: 30
                Rectangle { width: parent.width; height: 1; color: Theme.colorDivider }
                Text {
                    anchors.left: parent.left; anchors.leftMargin: Theme.spacingLg; anchors.verticalCenter: parent.verticalCenter
                    text: win.message || ((model.count === 1 ? qsTr("1 Objekt") : model.count + qsTr(" Objekte")) + (win.selCount ? " · " + win.selCount + qsTr(" ausgewählt") + (win.selCount === 1 ? " (" + fs.size(win.selPaths()[0]) + ")" : "") : ""))
                    color: win.message ? Theme.colorAccent : Theme.colorTextTertiary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                }
                Row {
                    anchors.right: parent.right; anchors.rightMargin: Theme.spacingLg; anchors.verticalCenter: parent.verticalCenter
                    spacing: 14
                    Text { text: fs.freeSpace(win.dir); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; anchors.verticalCenter: parent.verticalCenter }
                    Row {
                        id: hiddenToggle
                        property bool on: false
                        spacing: 6; anchors.verticalCenter: parent.verticalCenter
                        Text { text: qsTr("Versteckte"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; anchors.verticalCenter: parent.verticalCenter }
                        NSwitch { checked: hiddenToggle.on; onToggled: hiddenToggle.on = checked; scale: 0.8 }
                    }
                }
            }
        }
    }

    OpenWithDialog { id: openDialog; z: 10; onFailed: (text) => win.say(text); onClosed: grid.forceActiveFocus()
        Component.onCompleted: if (askOpen) Qt.callLater(() => open([askOpen])) } // vom Desktop aus geöffnet

    ViewPanel { id: viewPanel; view: model; z: 10; onClosed: grid.forceActiveFocus() }
    PropertiesDialog { id: propsDialog; z: 10; onClosed: grid.forceActiveFocus()
        Component.onCompleted: if (askProperties.length) Qt.callLater(() => open(askProperties)) } // vom Desktop aus geöffnet

    // Kontextmenü (Glasplatte innerhalb des Fensters)
    MouseArea {
        anchors.fill: parent; visible: menu.visible; acceptedButtons: Qt.AllButtons
        onPressed: menu.visible = false
    }
    Rectangle {
        id: menu
        property var items: []
        visible: false
        width: 220; height: col.implicitHeight + 12; radius: Theme.radiusLg
        transformOrigin: Item.TopLeft
        ParallelAnimation {
            id: menuIn
            NumberAnimation { target: menu; property: "scale"; from: 0.92; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
            NumberAnimation { target: menu; property: "opacity"; from: 0; to: 1; duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
        }
        color: "#E61E2B35"; border.width: 1; border.color: Theme.colorEdgeLight
        function openAt(p, t) {
            const one = win.selCount === 1, ps = win.selPaths()
            const allFolders = ps.length > 0 && ps.every(p => fs.kind(p) === "folder")
            show(p, t ? [
                { label: qsTr("Öffnen"), on: one, act: () => { const p = win.selPaths()[0]; win.activate(p, fs.kind(p) === "folder") } },
            ].concat(allFolders ? [{ label: qsTr("In neuem Tab öffnen"), on: true, act: () => ps.forEach(p => win.newTab(p, false)) }].concat(win.pinItem(ps)) : []).concat(one && openWith.runKind(t) ? [{ label: qsTr("Ausführen"), on: true, act: () => win.runFile(t) }] : []).concat([
                { label: qsTr("Öffnen mit …"), on: true, act: () => openDialog.open(win.selPaths()) }
            ]).concat(fs.archives(ps) ? [{ label: qsTr("Hier entpacken"), on: true, act: () => copier.extract(win.selPaths(), win.dir) }] : []).concat([
                { label: qsTr("Als ZIP packen"), on: true, act: () => copier.pack(win.selPaths(), win.dir) }
            ]).concat(one && fs.kind(t) === "image" ? [{ label: qsTr("Als Hintergrund festlegen"), on: true, act: () => { win.say(qsTr("Hintergrund wird gesetzt …")); fs.setWallpaper(t) } }] : []).concat([
                { label: qsTr("Umbenennen"), key: "F2", on: one, act: () => win.renaming = win.selPaths()[0] },
                { label: qsTr("Kopieren"), key: qsTr("Strg+C"), on: true, act: () => win.doCopy(false) },
                { label: qsTr("Ausschneiden"), key: qsTr("Strg+X"), on: true, act: () => win.doCopy(true) },
                { label: qsTr("In den Papierkorb"), key: qsTr("Entf"), on: true, danger: true, act: () => win.doTrash() },
                { label: qsTr("Eigenschaften"), key: qsTr("Alt+Eingabe"), on: true, act: () => win.showProperties() }
            ]) : [
                { label: qsTr("Neuer Ordner"), key: qsTr("Strg+⇧+N"), on: true, act: () => win.newFolder() },
                { label: qsTr("Neuer Tab"), key: qsTr("Strg+T"), on: true, act: () => win.newTab(win.dir, true) },
                { label: qsTr("Einfügen"), key: qsTr("Strg+V"), on: transfer.clipboard().paths.length > 0, act: () => win.doPaste() },
                { label: hiddenToggle.on ? qsTr("Versteckte ausblenden") : qsTr("Versteckte anzeigen"), key: qsTr("Strg+H"), on: true, act: () => hiddenToggle.on = !hiddenToggle.on }
            ].concat(win.pinItem([win.dir])).concat([{ label: model.list ? qsTr("Als Kacheln anzeigen") : qsTr("Als Liste anzeigen"), on: true, act: () => model.list = !model.list }, { label: qsTr("Sortieren und filtern …"), on: true, act: () => viewPanel.open(viewButton) }, { label: qsTr("Eigenschaften"), key: qsTr("Alt+Eingabe"), on: true, act: () => win.showProperties() }]))
        }
        function show(p, list) {
            items = list
            x = Math.min(p.x, win.width - width - 8); y = Math.max(8, Math.min(p.y, win.height - (items.length * 32 + 12) - 8))
            visible = true; menuIn.restart()
        }
        Rectangle { z: -1; anchors.fill: parent; anchors.topMargin: 6; anchors.margins: -4; radius: parent.radius + 4; color: Qt.rgba(0, 0, 0, 0.22) }
        Column {
            id: col; x: 6; y: 6; width: parent.width - 12
            Repeater {
                model: menu.items
                delegate: Rectangle {
                    required property var modelData
                    width: col.width; height: 32; radius: Theme.radiusSm
                    color: im.containsMouse && modelData.on ? (modelData.danger ? Qt.rgba(1, 0.6, 0.5, 0.16) : Theme.colorStateHover) : "transparent"
                    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    opacity: modelData.on ? 1 : 0.4
                    Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: modelData.label; color: modelData.danger ? Theme.colorDanger : Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                    Text { anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter; text: modelData.key || ""; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                    MouseArea { id: im; anchors.fill: parent; hoverEnabled: true; enabled: modelData.on; onClicked: { menu.visible = false; modelData.act() } }
                }
            }
        }
    }
}
