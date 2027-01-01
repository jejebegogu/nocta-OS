// Die Map des DM: Ansicht, Werkzeuge und alles, was mit der Maus passiert
import QtQuick
import Nocta.Battlemap
import Nocta.Design
Item {
    id: s
    property alias view: view
    readonly property var info: view.info
    readonly property real cell: info.cell || 70
    readonly property string tool: win.tool
    property bool spacing              // Leertaste: schieben
    property point mouse               // in Bildpunkten der Map
    property var drag: null            // was gerade gezogen wird
    property var box: null             // Auswahlrahmen, Nebel-Kasten, Raum, Raster-Messung
    property var lasso: []
    property var ghostWall: null
    property var ghostDoor: null
    readonly property real tol: 9 / view.zoom
    readonly property rect seen: Qt.rect(-view.shift.x / view.zoom, -view.shift.y / view.zoom, width / view.zoom, height / view.zoom)
    readonly property point middle: Qt.point(Math.max(0, Math.min(info.w || 0, seen.x + seen.width / 2)), Math.max(0, Math.min(info.h || 0, seen.y + seen.height / 2)))
    clip: true

    function toMap(x, y) { return Qt.point((x - view.shift.x) / view.zoom, (y - view.shift.y) / view.zoom) }
    function fit() {
        if (!view.some) return
        const top = 58, h = height - top - 14, z = Math.min((width - 28) / info.w, h / info.h)
        view.zoom = z; view.shift = Qt.point((width - info.w * z) / 2, top + (h - info.h * z) / 2); keep()
    }
    function keep() { if (view.some) board.setUi("view:" + board.cur, { z: view.zoom, x: middleFree().x, y: middleFree().y }) }
    function middleFree() { return toMap(width / 2, height / 2) }
    function center(x, y) { view.shift = Qt.point(width / 2 - x * view.zoom, height / 2 - y * view.zoom); keep() }
    function load() { const v = board.ui("view:" + board.cur); if (v && v.z) { view.zoom = v.z; center(v.x, v.y) } else fit() }
    function zoomAt(f, x, y) {
        const z = Math.max(0.02, Math.min(12, view.zoom * f)), p = toMap(x, y)
        view.zoom = z; view.shift = Qt.point(x - p.x * z, y - p.y * z); keep()
    }
    property string shown
    function sync() { if (view.some && info.id !== shown && width > 50) { shown = info.id; load() } }
    onWidthChanged: sync()
    Connections { target: view.scene; function onChanged() { Qt.callLater(s.sync) } }

    Rectangle { anchors.fill: parent; color: "#10181e" }
    MapView { id: view; anchors.fill: parent; mapId: board.cur }

    // ---- Zeichen nur für den DM ----
    Item {
        x: view.shift.x; y: view.shift.y; scale: view.zoom; transformOrigin: Item.TopLeft; visible: view.some
        readonly property real px: 1 / view.zoom
        id: marks
        AreaItem { visible: points.length > 3; flat: true; glow: 0.13; color: "#ffe9a0"; points: { const f = board.focus; board.combat; return f.kind === "tokens" && f.pieces && f.pieces.length === 1 && !board.plan.active ? board.sight(f.pieces[0]) : [] } } // was die gewählte Figur sieht
        Repeater { model: view.scene.pieces
            Rectangle { required property var row
                visible: win.picked[row.id] === true; x: row.x - width / 2; y: row.y - height / 2; width: row.w + 6 * marks.px; height: row.h + 6 * marks.px; radius: row.round ? width / 2 : 6 * marks.px
                color: "transparent"; border { width: 2.5 * marks.px; color: Theme.colorAccent } } }
        Repeater { model: view.scene.aoes
            Rectangle { required property var row; visible: win.picked[row.id] === true; x: row.x - width / 2; y: row.y - height / 2; width: 16 * marks.px; height: width; radius: width / 2; color: Theme.colorAccent; border { width: 2 * marks.px; color: "#062b26" } } }
        Repeater { model: view.scene.pins
            Item { id: pin; required property var row; x: row.x; y: row.y; scale: marks.px
                Rectangle { x: -13; y: -13; width: 26; height: 26; radius: 13; color: win.picked[pin.row.id] ? Theme.colorAccent : "#ffd866"; border { width: 2; color: "#3a2c05" }
                    Txt { anchors.centerIn: parent; text: "!"; font { pixelSize: 15; weight: Font.Black } color: "#3a2c05" } }
                Rectangle { visible: pin.row.title !== ""; x: 17; y: -11; width: pt.width + 14; height: 22; radius: 11; color: "#e01b2731"; Txt { id: pt; x: 7; height: 22; text: pin.row.title; font { pixelSize: 12; weight: Font.DemiBold } width: Math.min(implicitWidth, 220); elide: Text.ElideRight } } } }
        Rectangle { // Ausschnitt am Fernseher
            visible: win.partyOpen && board.live === board.cur && win.cam.mode !== "follow"; readonly property rect r: win.partySeen
            x: r.x; y: r.y; width: r.width; height: r.height; color: "transparent"; border { width: 2 * marks.px; color: "#b9a0ff" }
            Txt { scale: marks.px; transformOrigin: Item.BottomLeft; y: -height; text: "TV"; color: "#b9a0ff"; font.weight: Font.Bold } }
        Rectangle { // Größe ziehen
            readonly property var p: { const f = board.focus; return f.kind === "tokens" && f.pieces.length === 1 && !board.plan.active && s.tool === "select" ? f.pieces[0] : "" }
            readonly property var r: { view.scene.info; if (!p) return null; for (let i = 0; i < view.scene.pieces.count; ++i) { const q = view.scene.pieces.at(i); if (q.id === p) return q } return null }
            visible: !!r; x: r ? r.x + r.w / 2 - 2 * marks.px : 0; y: r ? r.y + r.h / 2 - 2 * marks.px : 0; width: 13 * marks.px; height: width; radius: width / 2; color: "white"; border { width: 2 * marks.px; color: Theme.colorAccentPressed }
            MouseArea { anchors { fill: parent; margins: -5 * marks.px } cursorShape: Qt.SizeFDiagCursor; preventStealing: true
                onPositionChanged: e => { const q = mapToItem(marks, e.x, e.y), r = parent.r; if (!r) return; let n = 2 * Math.max(Math.abs(q.x - r.x), Math.abs(q.y - r.y)) / s.cell; if (!(e.modifiers & Qt.AltModifier)) n = Math.max(0.5, Math.round(n * 2) / 2); if (Math.abs(n - r.size) > 0.01) board.setToken([r.token], "size", n) } } }
        // Werkzeug-Vorschau
        Rectangle { visible: !!s.box; x: s.box ? Math.min(s.box.x0, s.box.x1) : 0; y: s.box ? Math.min(s.box.y0, s.box.y1) : 0; width: s.box ? Math.abs(s.box.x1 - s.box.x0) : 0; height: s.box ? Math.abs(s.box.y1 - s.box.y0) : 0; color: s.tool === "hide" ? "#60000000" : "#225ee8d2"; border { width: 1.5 * marks.px; color: s.tool === "room" ? "#f08cff" : Theme.colorAccent }
            Txt { visible: s.tool === "room" || s.tool === "measure"; scale: marks.px; transformOrigin: Item.Bottom; anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.top; bottomMargin: 4 * marks.px } text: s.tool === "measure" ? win.measure + " × " + Math.max(1, Math.round(parent.height / (parent.width / win.measure || 1))) : Math.round(parent.width / s.cell * 10) / 10 + " × " + Math.round(parent.height / s.cell * 10) / 10; font.weight: Font.Bold; style: Text.Outline; styleColor: "black" } }
        Repeater { model: s.lasso.length > 1 ? s.lasso.length - 1 : 0; Stroke { required property int index; x1: s.lasso[index].x; y1: s.lasso[index].y; x2: s.lasso[index + 1].x; y2: s.lasso[index + 1].y; thick: 2 * marks.px; color: Theme.colorAccent } }
        Stroke { visible: !!s.ghostWall; readonly property var g: s.ghostWall || { x0: 0, y0: 0, x1: 0, y1: 0 }; x1: g.x0; y1: g.y0; x2: g.x1; y2: g.y1; thick: 5 * marks.px; color: "#f08cff" }
        Stroke { visible: !!s.ghostDoor && !!s.ghostDoor.wall; readonly property var g: s.ghostDoor || {}; x1: g.x1 || 0; y1: g.y1 || 0; x2: g.x2 || 0; y2: g.y2 || 0; thick: 9 * marks.px; color: "#ffb84a" }
        Rectangle { // wo die Wand anfangen würde
            readonly property point p: (s.tool === "wall" || s.tool === "room") && hand.containsMouse && !s.ghostWall ? board.wallSnap(s.mouse.x, s.mouse.y, s.tol, hand.alt) : Qt.point(0, 0)
            visible: (s.tool === "wall" || s.tool === "room") && hand.containsMouse && !s.ghostWall && !s.box; x: p.x - width / 2; y: p.y - height / 2; width: 10 * marks.px; height: width; radius: width / 2; color: "#f08cff" }
        Repeater { model: { const f = board.focus; view.scene.info; if (f.kind !== "door") return []; for (let i = 0; i < view.scene.walls.count; ++i) { const w = view.scene.walls.at(i); if (w.id === f.id) return [{ e: 0, x: w.x1, y: w.y1 }, { e: 1, x: w.x2, y: w.y2 }] } return [] } // Türenden
            Rectangle { required property var modelData; x: modelData.x - width / 2; y: modelData.y - height / 2; width: 12 * marks.px; height: width; radius: width / 2; color: "white"; border { width: 2 * marks.px; color: "#b06a00" } } }
        Rectangle { // Pinselgröße
            visible: (s.tool === "reveal" || s.tool === "hide") && (win.brush === "round" || win.brush === "square") && hand.containsMouse; readonly property real d: win.brushSize * s.cell
            readonly property point p: win.brush === "square" ? s.brushAt(s.mouse) : s.mouse
            x: p.x - d / 2; y: p.y - d / 2; width: d; height: d; radius: win.brush === "round" ? d / 2 : 0; color: "transparent"; border { width: 2 * marks.px; color: s.tool === "reveal" ? Theme.colorAccent : Theme.colorWarning } }
        AreaItem { visible: s.tool === "aoe" && (hand.containsMouse || !!s.drag); readonly property point p: s.drag && s.drag.kind === "aoe" ? s.drag.at : board.snapHalf(s.mouse.x, s.mouse.y)
            x: p.x; y: p.y; rotation: win.aoe.shape === "cone" || win.aoe.shape === "line" ? win.aoeRot : 0; transformOrigin: Item.TopLeft; shape: win.aoe.shape; reach: win.aoe.size * s.cell / (s.info.ft || 5); across: win.aoe.width * s.cell / (s.info.ft || 5); color: win.aoe.color; rim: s.cell * 0.05; opacity: 0.85 }
    }
    Laser { view: view; on: win.laserOn; at: win.laserAt }

    function brushAt(p) { // eckiger Pinsel sitzt auf ganzen Kästchen
        if (!info.snap) return p
        const n = Math.max(1, Math.round(win.brushSize)), c = cell, half = n / 2 * c
        return Qt.point(Math.round((p.x - info.ox - half) / c) * c + half + info.ox, Math.round((p.y - info.oy - half) / c) * c + half + info.oy)
    }
    function stroke(p) { const sq = win.brush === "square", a = sq ? brushAt(drag.last) : drag.last, b = sq ? brushAt(p) : p; board.fogStroke(a.x, a.y, b.x, b.y, (sq ? Math.max(info.snap ? 1 : 0.1, info.snap ? Math.round(win.brushSize) : win.brushSize) : win.brushSize) * cell, sq, tool === "hide"); drag.last = p }

    WheelArea {
        anchors.fill: parent
        onPan: (dx, dy) => { view.shift = Qt.point(view.shift.x + dx, view.shift.y + dy); s.keep() }
        onZoom: (n, x, y, mods) => {
            if (mods && (s.tool === "reveal" || s.tool === "hide")) win.brushSize = Math.max(0.25, Math.min(40, win.brushSize * Math.pow(1.15, n)))
            else if (mods && s.tool === "aoe") win.setAoe("size", Math.max(5, win.aoe.size + (n > 0 ? 5 : -5)))
            else s.zoomAt(Math.pow(1.16, n), x, y)
        }
        PinchHandler { target: null; property real was: 1; onActiveChanged: was = 1; onActiveScaleChanged: { s.zoomAt(activeScale / was, centroid.position.x, centroid.position.y); was = activeScale } }
        MouseArea {
            id: hand
            anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton; enabled: view.some
            property bool alt
            readonly property bool panning: s.drag && s.drag.kind === "pan"
            cursorShape: panning ? Qt.ClosedHandCursor : s.spacing || s.tool === "pan" ? Qt.OpenHandCursor : s.tool === "select" ? Qt.ArrowCursor : s.tool === "laser" ? Qt.BlankCursor : Qt.CrossCursor
            onExited: if (!pressed) win.laserOn = false
            onPressed: e => { win.calm(); alt = e.modifiers & Qt.AltModifier; const p = s.toMap(e.x, e.y); s.mouse = p; s.press(e, p) }
            onPositionChanged: e => { alt = e.modifiers & Qt.AltModifier; const p = s.toMap(e.x, e.y); s.mouse = p; s.move(e, p) }
            onReleased: e => s.release(e, s.toMap(e.x, e.y))
            onCanceled: { s.drag = null; s.box = null; s.lasso = []; s.ghostWall = null; s.ghostDoor = null; board.planCancel() }
            onDoubleClicked: e => { if (e.button === Qt.LeftButton && s.tool === "select" && board.kindOf(board.at(s.mouse.x, s.mouse.y, s.tol)) === "door") board.toggleDoor(board.at(s.mouse.x, s.mouse.y, s.tol)) }
        }
    }

    function press(e, p) {
        if (e.button === Qt.MiddleButton || (e.button === Qt.LeftButton && (spacing || tool === "pan"))) { drag = { kind: "pan", x: e.x, y: e.y, sx: view.shift.x, sy: view.shift.y }; return }
        if (e.button === Qt.RightButton) return rightClick(e, p)
        const more = e.modifiers & (Qt.ControlModifier | Qt.ShiftModifier), free = !!(e.modifiers & Qt.AltModifier)
        switch (tool) {
        case "select": {
            if (board.plan.active) {
                if (board.onGhost(p.x, p.y)) { drag = { kind: "plan" }; return }
                return win.toast(qsTr("Erst die Bewegung bestätigen (Enter) oder zurücknehmen (Rücktaste)"))
            }
            const id = board.at(p.x, p.y, tol), kind = board.kindOf(id)
            if (board.focus.kind === "door") for (const w of [0, 1]) { const d = doorEnd(w); if (d && Math.hypot(d.x - p.x, d.y - p.y) < 11 / view.zoom) { drag = { kind: "door", id: board.focus.id, end: w }; return } }
            if (!id) { if (!more) board.sel = []; drag = { kind: "band", more: !!more }; box = { x0: p.x, y0: p.y, x1: p.x, y1: p.y }; return }
            if (more) { board.toggleSel(id); return }
            if (board.sel.indexOf(id) < 0) board.sel = [id]
            drag = kind === "door" ? { kind: "door", id: id, end: 2, from: p } : kind === "wall" ? { kind: "walls", last: p } : { kind: "start", id: id, from: p, free: free }
            return
        }
        case "reveal": case "hide":
            if (tool === "reveal") board.fogAim(p.x, p.y)
            if (win.brush === "rect") { box = { x0: p.x, y0: p.y, x1: p.x, y1: p.y }; drag = { kind: "fogbox" } }
            else if (win.brush === "lasso") { lasso = [p]; drag = { kind: "lasso" } }
            else if (board.fogStart()) { drag = { kind: "fog", last: p }; stroke(p) }
            return
        case "aoe": drag = { kind: "aoe", at: board.snapHalf(p.x, p.y) }; return
        case "wall": { const a = board.wallSnap(p.x, p.y, tol, free); drag = { kind: "wall" }; ghostWall = { x0: a.x, y0: a.y, x1: a.x, y1: a.y }; return }
        case "room": case "measure": { const a = tool === "room" ? board.wallSnap(p.x, p.y, tol, free) : p; drag = { kind: tool }; box = { x0: a.x, y0: a.y, x1: a.x, y1: a.y }; return }
        case "door": drag = { kind: "newdoor", x: p.x, y: p.y }; ghostDoor = board.doorAt(p.x, p.y, p.x, p.y, tol * 2, free); return
        case "pin": board.addPin(p.x, p.y); win.tool = "select"; return
        case "laser": win.laserAt = p; win.laserOn = true; return
        }
    }
    function doorEnd(e) { for (let i = 0; i < view.scene.walls.count; ++i) { const w = view.scene.walls.at(i); if (w.id === board.focus.id) return e ? Qt.point(w.x2, w.y2) : Qt.point(w.x1, w.y1) } return null }
    function move(e, p) {
        if (tool === "laser" && !(drag && drag.kind === "pan")) { win.laserAt = p; win.laserOn = true }
        if (!drag) return
        const free = !!(e.modifiers & Qt.AltModifier)
        switch (drag.kind) {
        case "pan": view.shift = Qt.point(drag.sx + e.x - drag.x, drag.sy + e.y - drag.y); break
        case "start": if (Math.hypot(p.x - drag.from.x, p.y - drag.from.y) * view.zoom > 5 && board.planStart(drag.id, drag.from.x, drag.from.y, drag.free)) { drag = { kind: "plan" }; board.planTo(p.x, p.y) } break
        case "plan": board.planTo(p.x, p.y); break
        case "band": case "fogbox": case "measure": box = { x0: box.x0, y0: box.y0, x1: p.x, y1: p.y }; break
        case "room": { const a = board.wallSnap(p.x, p.y, tol, free); box = { x0: box.x0, y0: box.y0, x1: a.x, y1: a.y }; break }
        case "fog": stroke(p); break
        case "lasso": if (Math.hypot(p.x - lasso[lasso.length - 1].x, p.y - lasso[lasso.length - 1].y) * view.zoom > 4) lasso = lasso.concat([p]); break
        case "aoe": if (win.aoe.shape === "cone" || win.aoe.shape === "line") { if (Math.hypot(p.x - drag.at.x, p.y - drag.at.y) > cell / 3) { const a = Math.atan2(p.y - drag.at.y, p.x - drag.at.x) * 180 / Math.PI; win.aoeRot = free ? a : Math.round(a / 15) * 15 } } else drag = { kind: "aoe", at: board.snapHalf(p.x, p.y) }; break
        case "wall": { const a = board.wallEnd(ghostWall.x0, ghostWall.y0, p.x, p.y, tol, !!(e.modifiers & (Qt.AltModifier | Qt.ShiftModifier))); ghostWall = { x0: ghostWall.x0, y0: ghostWall.y0, x1: a.x, y1: a.y }; break }
        case "newdoor": ghostDoor = board.doorAt(drag.x, drag.y, p.x, p.y, tol * 2, free); break
        case "door": if (drag.end < 2 || Math.hypot(p.x - drag.from.x, p.y - drag.from.y) * view.zoom > 6) board.dragDoor(drag.id, drag.end, p.x, p.y, free); break
        case "walls": { const h = free ? 1 : cell / 2, dx = Math.round((p.x - drag.last.x) / h) * h, dy = Math.round((p.y - drag.last.y) / h) * h; if (dx || dy) { board.dragWalls(dx, dy, free); drag.last = Qt.point(drag.last.x + dx, drag.last.y + dy) } break }
        }
    }
    function release(e, p) {
        const d = drag, b = box
        drag = null; box = null
        if (!d) return
        switch (d.kind) {
        case "pan": keep(); break
        case "plan": board.planDrop(); break
        case "band": if (Math.hypot(b.x1 - b.x0, b.y1 - b.y0) * view.zoom > 5) board.selectIn(b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0, d.more); break
        case "fogbox": if (board.fogStart()) { board.fogShape([Qt.point(b.x0, b.y0), Qt.point(b.x1, b.y0), Qt.point(b.x1, b.y1), Qt.point(b.x0, b.y1)], tool === "hide"); board.fogEnd() } break
        case "lasso": { const l = lasso; lasso = []; if (l.length > 2 && board.fogStart()) { board.fogShape(l, tool === "hide"); board.fogEnd() } break }
        case "fog": board.fogEnd(); break
        case "aoe": board.addAoe({ shape: win.aoe.shape, size: win.aoe.size, width: win.aoe.width, color: win.aoe.color, name: win.aoe.name, x: d.at.x, y: d.at.y, rot: win.aoeRot }); break
        case "wall": board.addWall(ghostWall.x0, ghostWall.y0, ghostWall.x1, ghostWall.y1); ghostWall = null; break
        case "room": board.addRoom(b.x0, b.y0, b.x1, b.y1); break
        case "measure": if (Math.abs(b.x1 - b.x0) * view.zoom > 8) { board.measureGrid(Math.min(b.x0, b.x1), Math.min(b.y0, b.y1), Math.abs(b.x1 - b.x0), Math.abs(b.y1 - b.y0), win.measure); win.tool = "select"; win.gridOpen = true } break
        case "newdoor": if (ghostDoor && ghostDoor.wall) board.addDoor(ghostDoor); else win.toast(qsTr("Eine Tür braucht eine Wand. Zieh sie direkt auf der Wand.")); ghostDoor = null; break
        }
    }
    function rightClick(e, p) {
        const id = board.at(p.x, p.y, tol), kind = board.kindOf(id)
        if (kind === "door") return board.toggleDoor(id)
        if (!id) { board.sel = []; if (tool !== "select") win.tool = "select"; return }
        if (board.sel.indexOf(id) < 0) board.sel = [id]
        const ids = board.sel, f = board.focus, at = hand.mapToItem(null, e.x, e.y)
        if (f.kind !== "tokens") return win.menu(at, [{ n: qsTr("Löschen"), g: "trash", danger: true, f: () => board.removeSel() }])
        win.menu(at, [
            f.hidden ? { n: qsTr("Der Party zeigen"), g: "eye", f: () => board.setHidden(ids, false) } : { n: qsTr("Vor der Party verstecken"), g: "noeye", f: () => board.setHidden(ids, true) },
            { n: qsTr("Status …"), g: "aoe", f: () => win.openStatus(f.tokens) },
            { n: qsTr("In die Initiative würfeln"), g: "dice", f: () => board.rollInit(f.tokens) },
            f.n === 1 ? { n: qsTr("Kopieren …"), g: "copy", f: () => win.askCopies(f.tokens[0], f.first.name) } : null,
            { sep: true },
            ...win.itemLayers().map(l => ({ n: qsTr("Auf Ebene: ") + l.name, g: l.id === f.layer ? "check" : "layers", f: () => board.toLayer(ids, l.id) })),
            { sep: true },
            { n: qsTr("Von der Map nehmen"), g: "x", danger: true, f: () => board.removeSel() }].filter(x => x))
    }

    // Knöpfe am Ziel einer geplanten Bewegung, für Finger und Maus
    Row {
        readonly property var p: board.plan
        readonly property var end: p.active && !p.free && p.cells.length > 1 ? p.cells[p.cells.length - 1] : null
        visible: !!end && !(s.drag && s.drag.kind === "plan"); spacing: 6
        x: end ? Math.max(8, Math.min(s.width - width - 8, view.shift.x + end.x * view.zoom - width / 2)) : 0
        y: end ? Math.max(8, Math.min(s.height - height - 8, view.shift.y + (end.y + p.unit * 0.6) * view.zoom + 8)) : 0
        Btn { small: true; kind: "primary"; glyph: "check"; text: qsTr("Bewegen"); tip: qsTr("Enter"); onHit: board.planCommit() }
        Btn { small: true; glyph: "undo"; text: ""; tip: qsTr("Letzten Schritt zurück (Entf)"); onHit: board.planBack(); color: "#e0243440" }
        Btn { small: true; glyph: "x"; text: ""; tip: qsTr("Zurücksetzen (Rücktaste)"); onHit: board.planCancel(); color: "#e0243440" }
    }

    Column { // noch keine Map
        visible: !view.some; anchors.centerIn: parent; spacing: 14
        Glyph { anchors.horizontalCenter: parent.horizontalCenter; name: "grid"; width: 64; height: 64; weight: 1; color: Theme.colorAccent }
        Txt { anchors.horizontalCenter: parent.horizontalCenter; text: qsTr("Noch keine Map"); font { pixelSize: 22; weight: Font.DemiBold } }
        Txt { anchors.horizontalCenter: parent.horizontalCenter; text: qsTr("Zieh ein Bild, ein GIF oder deine GIMP-Datei hier hinein."); color: Theme.colorTextSecondary }
        Row { anchors.horizontalCenter: parent.horizontalCenter; spacing: 8
            Btn { kind: "primary"; text: qsTr("Map wählen"); onHit: win.chooseMap() }
            Btn { text: qsTr("GIMP-Datei einlesen"); onHit: win.chooseXcf() }
            Btn { text: qsTr("Leere Map"); onHit: win.askBlank() } } }
}
