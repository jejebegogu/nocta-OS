// Die Map mit allem darauf, für DM und Party. Kinder rechnen in Bildpunkten der Map; `zoom` und `shift` legen den Ausschnitt fest
import QtQuick
import Nocta.Battlemap
import Nocta.Design
Item {
    id: v
    property string mapId
    property bool party
    property bool calm                // ohne Bewegung und Kleinkram (Übersicht)
    property real zoom: 1
    property point shift
    property alias info: scene.info
    property alias scene: scene
    property alias world: world
    readonly property bool some: (info.w || 0) > 0
    property int clock: 0             // Takt für Ringe und Leuchten, 30 Bilder je Sekunde
    readonly property real fine: { let f = 1; while (f < 4 && f < zoom * Screen.devicePixelRatio) f *= 1.5; return f }
    clip: true
    Timer { interval: 33; repeat: true; running: v.visible && !v.calm && Theme.motionFactor > 0 && scene.legend.length + (board.combat.round || 0) > 0; onTriggered: v.clock = (v.clock + 1) % 3600000 }
    MapScene { id: scene; board: win.battle; mapId: v.mapId; party: v.party }

    Item {
        id: world
        x: v.shift.x; y: v.shift.y; width: v.info.w || 0; height: v.info.h || 0
        transformOrigin: Item.TopLeft; scale: v.zoom
        visible: v.some

        Rectangle { anchors.fill: parent; color: "#26323b" }
        Loader { anchors.fill: parent; sourceComponent: !v.info.img ? undefined : v.info.anim && !v.calm ? moving : still
            Component { id: still; Image { source: v.info.img || ""; asynchronous: true; mipmap: true; cache: true; autoTransform: true; sourceSize: v.calm ? Qt.size(700, 0) : undefined } }
            Component { id: moving; AnimatedImage { source: v.info.img || ""; cache: false; mipmap: true } } }
        GridItem { anchors.fill: parent; z: 1; visible: !!v.info.grid && (!v.party || v.info.gridParty) && !v.calm; cell: v.info.cell || 70; ox: v.info.ox || 0; oy: v.info.oy || 0; line: Math.max((v.info.cell || 70) * 0.015, 1 / v.zoom); color: Qt.alpha(v.info.color || "black", v.info.alpha || 0) }

        Repeater { model: scene.aoes
            Item { id: a
                required property var row
                readonly property real k: v.info.cell / v.info.ft
                x: row.x; y: row.y; z: row.z; rotation: row.shape === "cone" || row.shape === "line" ? row.rot : 0; transformOrigin: Item.TopLeft
                opacity: row.hidden ? 0.4 : 1
                AreaItem { shape: a.row.shape; reach: a.row.size * a.k; across: a.row.width * a.k; color: a.row.color; rim: v.info.cell * 0.05; glow: 0.26
                    SequentialAnimation on opacity { running: !v.calm && Theme.motionFactor > 0 && v.visible; loops: Animation.Infinite; NumberAnimation { to: 0.72; duration: 1500; easing.type: Easing.InOutSine } NumberAnimation { to: 1; duration: 1500; easing.type: Easing.InOutSine } } }
                Txt { visible: a.row.name !== "" && !v.calm; text: a.row.name; rotation: -a.rotation; font { pixelSize: Math.max(1, v.info.cell * 0.24); weight: Font.DemiBold } style: Text.Outline; styleColor: "#b0000000"; x: (a.row.shape === "cone" ? a.row.size * a.k * 0.66 : a.row.shape === "line" ? a.row.size * a.k / 2 : 0) - width / 2; y: -height / 2 }
            } }
        Repeater { model: scene.pieces; TokenView { view: v } }
        Repeater { model: scene.walls // Wände und Türen; unter dem Nebel, damit sie der Party nichts verraten
            Item { id: w
                required property var row
                readonly property bool sel: !v.party && win.picked[row.id] === true
                readonly property real px: 1 / v.zoom
                z: v.party ? 900 : 80000
                Stroke { visible: !w.row.door; x1: w.row.x1; y1: w.row.y1; x2: w.row.x2; y2: w.row.y2; thick: v.party ? v.info.cell * 0.12 : Math.max(v.info.cell * 0.07, 4 * w.px); color: v.party ? "#d9cdb8" : w.sel ? Theme.colorAccent : "#f08cff"; border { width: w.px; color: "#90000000" } }
                Item { visible: w.row.door
                    Stroke { visible: !!w.row.open; x1: w.row.x1; y1: w.row.y1; x2: w.row.x2; y2: w.row.y2; thick: Math.max(v.info.cell * 0.05, 3 * w.px); color: "#803b2a12" }
                    Stroke { // das Blatt, offen um 75° geschwenkt
                        id: leaf
                        readonly property real a: Math.atan2(w.row.y2 - w.row.y1, w.row.x2 - w.row.x1) + swing
                        readonly property real len: Math.hypot(w.row.x2 - w.row.x1, w.row.y2 - w.row.y1)
                        property real swing: w.row.open ? -1.3 : 0
                        Behavior on swing { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.OutCubic } }
                        x1: w.row.x1; y1: w.row.y1; x2: w.row.x1 + Math.cos(a) * len; y2: w.row.y1 + Math.sin(a) * len
                        thick: Math.max(v.info.cell * 0.15, 7 * w.px); color: w.sel ? Theme.colorAccent : "#ffb84a"; border { width: w.px * 1.5; color: "#b0301c00" } }
                }
            } }
        Repeater { model: scene.fogs
            Item { id: f
                required property var row
                anchors.fill: parent; z: row.z + 990
                FogItem { anchors.fill: parent; board: win.battle; mapId: v.mapId; fog: f.row.id
                    color: v.party ? "black" : ["#070b0e", "#1d1446", "#0c3440", "#40200e", "#123a1c", "#3c1030"][f.row.n % 6]
                    opacity: v.party ? 1 : f.row.visible ? 0.66 : 0.14; Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } } }
                Txt { visible: !v.party && !v.calm && f.row.room; text: f.row.name; x: f.row.cx - width / 2; y: f.row.cy - height / 2; opacity: f.row.visible ? 0.9 : 0.4; font { pixelSize: Math.max(1, v.info.cell * 0.3); weight: Font.Bold } style: Text.Outline; styleColor: "#c0000000" }
            } }
        // Geplanter Weg. Die Party sieht ihn nur bei sichtbaren Figuren, und nur unter dem Nebel
        Item {
            id: way
            readonly property var p: board.plan
            visible: !!p.active && p.map === v.mapId && !v.calm && !(v.party && p.secret); z: v.party ? p.z || 0 : 90000
            readonly property color tone: !visible || p.free || !p.speed || p.ft <= p.speed ? "#dfe9ea" : p.ft <= 2 * p.speed ? Theme.colorWarning : Theme.colorDanger
            Repeater { model: way.visible && !way.p.free ? way.p.cells : []
                Item { required property var modelData; required property int index
                    Rectangle { x: parent.modelData.x - width / 2; y: parent.modelData.y - height / 2; width: way.p.unit * 0.86; height: width; radius: width * 0.18; color: "#6e39444c"; border { width: way.p.unit * 0.03; color: Qt.alpha(way.tone, 0.75) }
                        Txt { visible: parent.parent.index > 0; anchors.centerIn: parent; text: Math.round(parent.parent.modelData.n * 10) / 10; font { pixelSize: Math.max(1, way.p.unit * 0.3); weight: Font.Bold } color: way.tone; style: Text.Outline; styleColor: "#a0000000" } } } }
            Repeater { model: way.visible ? way.p.ghosts.filter(g => !(v.party && g.hidden)) : []
                Item { required property var modelData
                    Image { visible: !parent.modelData.aoe; x: parent.modelData.x - width / 2; y: parent.modelData.y - height / 2; width: parent.modelData.w || 0; height: parent.modelData.h || 0; opacity: 0.6; source: parent.modelData.img ? "image://token/" + parent.modelData.img + "?" + (parent.modelData.round ? "r" : "") : ""; sourceSize: Qt.size(256, 256); fillMode: Image.PreserveAspectFit; mipmap: true }
                    Loader { active: !!parent.modelData.aoe; sourceComponent: AreaItem { readonly property var g: parent.parent.modelData; x: g.x; y: g.y; rotation: g.shape === "cone" || g.shape === "line" ? g.rot : 0; transformOrigin: Item.TopLeft; shape: g.shape; reach: g.size * v.info.cell / v.info.ft; across: g.width * v.info.cell / v.info.ft; color: g.color; rim: v.info.cell * 0.05 } } } }
            Rectangle { // Summe über dem Ziel
                readonly property var end: way.visible && way.p.cells.length ? way.p.cells[way.p.cells.length - 1] : null
                visible: !!end && !way.p.free && end.n > 0
                x: (end ? end.x : 0) - width / 2; y: (end ? end.y : 0) - way.p.unit * 0.62 - height; width: sum.implicitWidth + height * 0.9; height: v.info.cell * 0.44 || 1; radius: height / 2; color: "#f0101a20"; border { width: height * 0.05; color: way.tone }
                Txt { id: sum; anchors.centerIn: parent; text: way.visible ? Math.round(way.p.ft * 10) / 10 + (way.p.speed ? " / " + way.p.speed : "") + " ft" : ""; font { pixelSize: Math.max(1, parent.height * 0.56); weight: Font.Bold } color: way.tone } }
        }
    }
}
