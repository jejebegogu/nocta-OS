// GIMP-Datei einlesen: je Ebene sagen, ob sie Map, Token oder Nebel ist
import QtQuick
import Nocta.Design
Rectangle {
    id: x
    property var info: null
    property bool busy
    property int tick: 0
    property bool fit: true
    property string target: "new"
    property int cell: 70
    visible: busy || !!info; anchors.fill: parent; color: Theme.colorOverlay
    function open(path) { info = null; busy = true; board.xcfOpen(path) }
    function close() { info = null; busy = false; board.xcfClose() }
    Connections { target: board; function onXcfReady(i) { x.busy = false; if (i.error) return win.toast(i.error); x.cell = i.cell; x.target = "new"; x.tick++; x.info = i } }
    readonly property int count: { let n = 0; if (info) for (const l of info.layers) if (l.role === "token") n += l.split ? l.parts : 1; return n }
    function put(i, k, v) { const o = Object.assign({}, info); o.layers = info.layers.slice(); o.layers[i] = Object.assign({}, o.layers[i]); o.layers[i][k] = v; const y = list.contentY; info = o; list.contentY = y }
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onWheel: e => e.accepted = true }
    Card { visible: x.busy; anchors.centerIn: parent; width: 300; height: 80; Txt { anchors.centerIn: parent; text: qsTr("GIMP-Datei wird gelesen …") } }
    Card { visible: !!x.info; anchors.centerIn: parent; width: Math.min(720, x.width - 40); height: Math.min(640, x.height - 40)
        Column { id: head; x: 18; y: 18; width: parent.width - 36; spacing: 10
            Txt { text: x.info ? x.info.name : ""; font { pixelSize: 17; weight: Font.DemiBold } }
            Txt { width: parent.width; wrapMode: Text.Wrap; color: Theme.colorTextSecondary; text: x.info ? qsTr("%1 Ebenen gefunden. Daraus werden %2 bewegliche Tokens, die genau dort liegen, wo sie in GIMP lagen.").arg(x.info.layers.length).arg(x.count) : "" }
            Row { spacing: 14
                Segments { visible: board.cur !== ""; value: x.target; onPick: k => x.target = k; rows: [{ k: "new", n: qsTr("Neue Map") }, { k: "current", n: qsTr("Auf die aktuelle Map") }] }
                Field { visible: x.target === "new"; width: 110; label: qsTr("Kästchen in px"); value: String(x.cell); tip: x.info && x.info.grid ? qsTr("Aus dem GIMP-Raster") : qsTr("Geschätzt nach der häufigsten Token-Größe"); onDone: t => x.cell = Math.max(4, parseInt(t) || 70) }
                Toggle { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Auf Kästchen einpassen"); tip: qsTr("Größe auf ganze Kästchen runden und einrasten"); on: x.fit; onFlip: v => x.fit = v } } }
        ListView { id: list; anchors { top: head.bottom; topMargin: 12; bottom: foot.top; bottomMargin: 12; left: parent.left; right: parent.right; leftMargin: 18; rightMargin: 18 } clip: true; spacing: 4; model: x.info ? x.info.layers : []; boundsBehavior: Flickable.StopAtBounds
            delegate: Rectangle { id: l; required property var modelData; required property int index; width: ListView.view.width; height: 56; radius: Theme.radiusSm; color: "#0effffff"; opacity: modelData.role === "skip" ? 0.5 : 1
                Image { x: 6; y: 6; width: 44; height: 44; source: "image://xcf/" + l.index + "?" + x.tick; fillMode: Image.PreserveAspectFit }
                Txt { x: 60; y: 8; width: parent.width - 60 - right.width - 12; elide: Text.ElideRight; text: l.modelData.name; font.weight: Font.Medium }
                Txt { x: 60; y: 29; width: parent.width - 60 - right.width - 12; elide: Text.ElideRight; font.pixelSize: 11; color: Theme.colorTextTertiary; text: (l.modelData.group ? l.modelData.group + " · " : "") + l.modelData.w + " × " + l.modelData.h + (l.modelData.visible ? "" : " · " + qsTr("ausgeblendet, kommt versteckt")) }
                Row { id: right; anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter } spacing: 10
                    Toggle { visible: l.modelData.role === "token" && l.modelData.parts > 1; anchors.verticalCenter: parent.verticalCenter; text: qsTr("in %1 Tokens teilen").arg(l.modelData.parts); tip: qsTr("Getrennte Bilder auf dieser Ebene werden einzelne Tokens"); on: !!l.modelData.split; onFlip: v => x.put(l.index, "split", v) }
                    Segments { value: l.modelData.role; onPick: k => x.put(l.index, "role", k); rows: [{ k: "map", n: qsTr("Map") }, { k: "token", n: qsTr("Token") }, { k: "fog", n: qsTr("Nebel") }, { k: "skip", n: qsTr("Weglassen") }] } } } }
        Row { id: foot; anchors { right: parent.right; bottom: parent.bottom; margins: 18 } spacing: 8
            Btn { text: qsTr("Abbrechen"); onHit: x.close() }
            Btn { kind: "primary"; text: qsTr("Übernehmen"); onHit: { const c = { layers: x.info.layers, target: x.target, cell: x.cell, fit: x.fit, name: x.info.name }; x.info = null; board.xcfImport(c) } } } }
}
