// Werkzeuge über der Map, darunter die Einstellungen des gewählten
import QtQuick
import Nocta.Design
Column {
    id: t
    spacing: 8
    readonly property var presets: [["Moonbeam", "circle", 5, "#bfe9ff"], ["Fireball", "circle", 20, "#ff6a2a"], ["Spirit Guardians", "circle", 15, "#ffe98a"], ["Darkness", "circle", 15, "#4a3a70"], ["Silence", "circle", 20, "#8fa4a9"], ["Cloudkill", "circle", 20, "#7ddc5a"], ["Web", "square", 20, "#ffffff"], ["Entangle", "square", 20, "#3fbf6a"], ["Cloud of Daggers", "square", 5, "#a347ff"], ["Burning Hands", "cone", 15, "#ff8a2a"], ["Cone of Cold", "cone", 60, "#4fd8ff"], ["Lightning Bolt", "line", 100, "#5b9bff"], ["Wall of Fire", "line", 60, "#ff4a3a"]]
    Card { anchors.horizontalCenter: parent.horizontalCenter; width: tools.width + 12; height: 42; radius: 21
        Row { id: tools; x: 6; anchors.verticalCenter: parent.verticalCenter; spacing: 2
            Repeater { model: [["select", "select", qsTr("Auswählen und bewegen (V)")], ["pan", "pan", qsTr("Map schieben (H, Leertaste oder mittlere Maustaste)")], null,
                    ["reveal", "reveal", qsTr("Nebel wegradieren (E)")], ["hide", "hide", qsTr("Nebel malen (B)")], null,
                    ["aoe", "aoe", qsTr("Zauberfläche (A)")], null, ["wall", "wall", qsTr("Wand ziehen (W)")], ["room", "room", qsTr("Raum aufziehen (R)")], ["door", "door", qsTr("Tür in eine Wand setzen (D)")], null,
                    ["pin", "pin", qsTr("Geheime Notiz (N)")], ["laser", "laser", qsTr("Laserpointer (L oder T)")]]
                Loader { required property var modelData; anchors.verticalCenter: parent.verticalCenter; sourceComponent: modelData ? btn : gap
                    Component { id: gap; Item { width: 11; height: 20; Rectangle { x: 5; width: 1; height: 20; color: Theme.colorBorder } } }
                    Component { id: btn; IconBtn { size: 32; name: modelData[1]; tip: modelData[2]; on: win.tool === modelData[0]; onHit: win.tool = modelData[0] } } } }
            Item { width: 11; height: 32; Rectangle { x: 5; y: 6; width: 1; height: 20; color: Theme.colorBorder } }
            IconBtn { size: 32; name: "grid"; tip: qsTr("Raster einstellen (G)"); on: win.gridOpen; onHit: win.gridOpen = !win.gridOpen }
            IconBtn { size: 32; name: "fit"; tip: qsTr("Ganze Map zeigen (F)"); onHit: win.stage.fit() } } }

    Card { visible: win.tool === "reveal" || win.tool === "hide"; anchors.horizontalCenter: parent.horizontalCenter; width: fog.width + 24; height: 44; radius: 22
        Row { id: fog; x: 12; anchors.verticalCenter: parent.verticalCenter; spacing: 10
            Segments { rows: [{ k: "round", g: "circle", tip: qsTr("Runder Pinsel") }, { k: "square", g: "square", tip: qsTr("Eckiger Pinsel, sitzt auf Kästchen") }, { k: "rect", g: "rect", tip: qsTr("Rechteck aufziehen") }, { k: "lasso", g: "lasso", tip: qsTr("Frei umfahren") }]; value: win.brush; onPick: k => win.brush = k }
            Slide { visible: win.brush === "round" || win.brush === "square"; anchors.verticalCenter: parent.verticalCenter; from: 0; to: 1; value: Math.sqrt((win.brushSize - 0.25) / 24.75); onSlid: v => win.brushSize = 0.25 + v * v * 24.75; tip: qsTr("Größe (Strg und Mausrad, oder + und −)") }
            Txt { visible: win.brush === "round" || win.brush === "square"; anchors.verticalCenter: parent.verticalCenter; width: 44; text: (Math.round(win.brushSize * 10) / 10) + " ▦"; color: Theme.colorTextSecondary }
            Txt { anchors.verticalCenter: parent.verticalCenter; text: win.fogName(); color: Theme.colorAccent; width: Math.min(140, implicitWidth); elide: Text.ElideRight }
            Btn { small: true; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Alles zu"); onHit: board.fogFill(board.fogLayer(), true) }
            Btn { small: true; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Alles auf"); onHit: board.fogFill(board.fogLayer(), false) } } }

    Card { visible: win.tool === "aoe"; anchors.horizontalCenter: parent.horizontalCenter; width: aoe.width + 24; height: aoe.height + 16; radius: 22
        Column { id: aoe; x: 12; y: 8; spacing: 8
            Row { spacing: 10
                Segments { rows: [{ k: "circle", g: "circle", tip: qsTr("Kreis, Größe ist der Radius") }, { k: "square", g: "square", tip: qsTr("Würfel") }, { k: "cone", g: "cone", tip: qsTr("Kegel, zum Drehen ziehen") }, { k: "line", g: "line", tip: qsTr("Linie, zum Drehen ziehen") }]; value: win.aoe.shape; onPick: k => win.setAoe("shape", k) }
                IconBtn { anchors.verticalCenter: parent.verticalCenter; name: "down"; tip: qsTr("5 ft kleiner"); onHit: win.setAoe("size", Math.max(5, win.aoe.size - 5)) }
                Field { width: 62; center: true; anchors.verticalCenter: parent.verticalCenter; value: win.aoe.size + " ft"; onDone: t => { const n = parseFloat(t.replace(",", ".")); if (n > 0) win.setAoe("size", Math.min(2000, n)) } }
                IconBtn { anchors.verticalCenter: parent.verticalCenter; name: "up"; tip: qsTr("5 ft größer"); onHit: win.setAoe("size", win.aoe.size + 5) }
                Field { visible: win.aoe.shape === "line"; width: 62; center: true; anchors.verticalCenter: parent.verticalCenter; tip: qsTr("Breite der Linie"); value: win.aoe.width + " ft"; onDone: t => { const n = parseFloat(t.replace(",", ".")); if (n > 0) win.setAoe("width", Math.min(2000, n)) } }
                Field { width: 130; anchors.verticalCenter: parent.verticalCenter; placeholder: qsTr("Name auf der Map"); value: win.aoe.name; onDone: t => win.setAoe("name", t) }
                Btn { id: spells; small: true; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Zauber"); glyph: "down"; onHit: win.menu(mapToItem(null, 0, height + 6), t.presets.map(p => ({ n: p[0] + "  ·  " + p[2] + " ft", dot: p[3], f: () => win.aoe = { name: p[0], shape: p[1], size: p[2], width: p[0] === "Wall of Fire" ? 5 : 5, color: p[3] } }))) } }
            Swatches { width: 484; value: win.aoe.color; onPick: c => win.setAoe("color", c) } } }

    Card { visible: win.tool === "wall" || win.tool === "room" || win.tool === "door"; anchors.horizontalCenter: parent.horizontalCenter; width: wl.width + 28; height: 40; radius: 20
        Row { id: wl; x: 14; anchors.verticalCenter: parent.verticalCenter; spacing: 14
            Txt { anchors.verticalCenter: parent.verticalCenter; color: Theme.colorTextSecondary; text: win.tool === "wall" ? qsTr("Ziehen: gerade Wand. Umschalt: schräg, Alt: ohne Einrasten") : win.tool === "room" ? qsTr("Ecke zu Ecke ziehen, dann rechts „Adaptive FOW“") : qsTr("Auf der Wand ziehen. Rechtsklick öffnet und schließt") }
            Toggle { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Party sieht Wände"); on: !!board.map.wallsParty; onFlip: v => board.setWallsParty(v) } } }

    Card { visible: win.gridOpen; anchors.horizontalCenter: parent.horizontalCenter; width: 620; height: gr.height + 24
        Column { id: gr; x: 14; y: 12; width: parent.width - 28; spacing: 10
            Row { spacing: 10
                Field { width: 90; label: qsTr("Kästchen in px"); value: String(Math.round((board.map.cell || 0) * 100) / 100); onDone: t => { const n = parseFloat(t.replace(",", ".")); if (n) board.setGrid("cell", n) } }
                Field { width: 74; label: qsTr("Versatz x"); value: String(Math.round((board.map.ox || 0) * 10) / 10); onDone: t => board.setGrid("ox", parseFloat(t.replace(",", ".")) || 0) }
                Field { width: 74; label: qsTr("Versatz y"); value: String(Math.round((board.map.oy || 0) * 10) / 10); onDone: t => board.setGrid("oy", parseFloat(t.replace(",", ".")) || 0) }
                Field { width: 90; label: qsTr("1 Kästchen in ft"); value: String(board.map.ft || 5); onDone: t => { const n = parseFloat(t.replace(",", ".")); if (n > 0) board.setGrid("ft", n) } }
                Field { width: 110; label: qsTr("Map ist breit (▦)"); tip: qsTr("Wie viele Kästchen die Map nebeneinander hat"); value: String(Math.round((board.map.w || 0) / (board.map.cell || 1) * 100) / 100); onDone: t => { const n = parseFloat(t.replace(",", ".")); if (n > 0) board.setGrid("cell", board.map.w / n) } } }
            Row { spacing: 10
                Btn { small: true; kind: "primary"; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Am Bild abmessen"); tip: qsTr("Einen Kasten über so viele gezeichnete Kästchen ziehen, wie daneben steht"); onHit: { win.tool = "measure"; win.gridOpen = false; win.toast(qsTr("Zieh jetzt einen Kasten über %1 Kästchen Breite").arg(win.measure)) } }
                Field { width: 46; center: true; value: String(win.measure); onDone: t => win.measure = Math.max(1, Math.min(200, parseInt(t) || 5)) }
                Txt { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Kästchen breit"); color: Theme.colorTextSecondary } }
            Flow { width: parent.width; spacing: 16
                Toggle { text: qsTr("Raster zeigen"); on: !!board.map.grid; onFlip: v => board.setGrid("grid", v) }
                Toggle { text: qsTr("auch der Party"); on: !!board.map.gridParty; onFlip: v => board.setGrid("gridParty", v) }
                Toggle { text: qsTr("Einrasten"); on: !!board.map.snap; onFlip: v => board.setGrid("snap", v) }
                Toggle { text: qsTr("Diagonal 5-10-5"); tip: qsTr("Jede zweite Diagonale zählt doppelt"); on: !!board.map.alt; onFlip: v => board.setGrid("alt", v) } }
            Row { spacing: 12
                Swatches { width: 484; value: board.map.color || "black"; onPick: c => board.setGrid("color", c) }
                Slide { width: 90; value: board.map.alpha || 0; onSlid: v => board.setGrid("alpha", v); tip: qsTr("Deckkraft") } } } }
}
