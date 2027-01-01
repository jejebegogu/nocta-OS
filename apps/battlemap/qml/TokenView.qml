// Eine Figur auf der Map: Bild, Status-Ringe, Lebensleiste, Leuchten beim Zug
import QtQuick
import Nocta.Battlemap
import Nocta.Design
Item {
    id: t
    required property var row
    property var view                 // MapView
    readonly property real cell: view.info.cell || 70
    readonly property bool dm: !view.party
    readonly property bool plain: t.band * view.zoom < 5 // so klein wäre die Schrift nur Grieß
    readonly property var st: row.st || []
    // Beim Ziehen den Weg abgehen, sonst einfach da stehen
    property var route: []
    property real walk: 0
    readonly property point at: {
        if (route.length < 2 || walk >= route.length - 1) return Qt.point(row.x, row.y)
        const i = Math.floor(walk), f = walk - i, a = route[i], b = route[i + 1]
        return Qt.point(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f)
    }
    NumberAnimation { id: step; target: t; property: "walk"; from: 0; easing.type: Easing.InOutSine; onFinished: t.route = [] }
    function go(r) { if (!Theme.motionFactor || r.length < 2) return; walk = 0; route = r; step.to = r.length - 1; step.duration = Math.min(1600, 130 + 130 * (r.length - 1)) * Theme.motionFactor; step.restart() }
    Connections { target: board
        function onMoved(piece, r) { if (piece === t.row.id) t.go(r) }
        function onHit(token, n) { if (token === t.row.token && !t.view.calm && (t.dm || t.row.flag === "party")) { up.text = (n > 0 ? "−" : "+") + Math.abs(n); up.color = n > 0 ? "#ff6a55" : "#6ff0a0"; rise.restart() } } }

    width: row.w; height: row.h; x: at.x - width / 2; y: at.y - height / 2
    z: row.z
    opacity: row.hidden ? 0.42 : 1
    Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } }

    readonly property real wide: Math.max(width, height)
    readonly property real shrink: Math.max(0.78, 1 - 0.055 * st.length)
    readonly property real band: Math.max(wide * 0.085, cell * 0.085)

    Item { // wer dran ist, leuchtet
        visible: !!t.row.turn; anchors.centerIn: parent; width: t.wide + t.cell * 0.9; height: width; z: -1
        Repeater { model: 5; Rectangle { required property int index; anchors.centerIn: parent; width: t.wide + t.cell * (0.16 + index * 0.16); height: width; radius: width / 2; color: Qt.rgba(1, 0.85, 0.35, 0.16 - index * 0.022) } }
        Rectangle { anchors.centerIn: parent; width: t.wide + t.cell * 0.12; height: width; radius: width / 2; color: "transparent"; border { width: t.cell * 0.05; color: "#ffe08a" } }
        scale: t.view.calm || !Theme.motionFactor ? 1 : 1 + 0.05 * Math.sin(t.view.clock * 0.11)
    }
    Loader { // Bild
        id: pic
        anchors.centerIn: parent; width: t.width * t.shrink; height: t.height * t.shrink
        sourceComponent: t.row.anim && !t.view.calm ? moving : still
        Component { id: still; Image { source: t.row.img ? "image://token/" + t.row.img + "?" + (t.row.round ? "r" : "") + (t.row.dead ? "g" : "") : ""; sourceSize: t.row.size > 4 ? Qt.size(2048, 2048) : t.view.calm ? Qt.size(128, 128) : Qt.size(512, 512); fillMode: Image.PreserveAspectFit; mipmap: true; asynchronous: true } }
        Component { id: moving; AnimatedImage { source: board.assetUrl(t.row.img); cache: false; fillMode: Image.PreserveAspectFit; mipmap: true; opacity: t.row.dead ? 0.4 : 1 } }
        opacity: t.row.dead ? 0.75 : 1
    }
    Glyph { visible: !!t.row.dead; anchors.centerIn: parent; width: t.wide * 0.6; height: width; name: "x"; weight: 2.4; color: "#c8e05a4a" }
    Repeater { model: t.view.calm ? 0 : t.st
        RingItem {
            required property var modelData
            required property int index
            anchors.centerIn: parent
            width: t.wide * t.shrink + 2 * t.band * 1.12 * (index + 1); height: width
            text: t.plain ? "" : modelData.n + (t.dm && modelData.r ? " " + modelData.r : ""); color: modelData.c; band: t.band
            contentsScale: t.view.fine
            rotation: t.view.clock * (index % 2 ? -0.34 : 0.42) * (1 + index * 0.12)
        } }
    Repeater { model: t.view.calm ? t.st : 0 // in der Übersicht reicht die Farbe
        Rectangle { required property var modelData; required property int index; anchors.centerIn: parent; width: t.wide * t.shrink + t.band * 2 * (index + 1); height: width; radius: width / 2; color: "transparent"; border { width: t.band * 0.8; color: modelData.c } } }

    Rectangle { // Lebensleiste
        id: bar
        readonly property bool numbers: t.row.hp !== undefined
        readonly property real most: numbers ? Math.max(1, t.row.max + t.row.temp) : 1
        visible: !!t.row.bar && !t.row.dead && !t.view.calm
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.max(t.width * 0.94, t.cell * 0.94); height: numbers ? t.cell * 0.23 : t.cell * 0.12; y: t.height - height * 0.75
        radius: height / 2; color: "#e60b1116"; border { width: t.cell * 0.016; color: "#66ffffff" }
        Item { anchors { fill: parent; margins: t.cell * 0.026 } clip: true
            Rectangle { id: life; height: parent.height; radius: height / 2; width: bar.numbers ? parent.width * t.row.hp / bar.most : parent.width
                color: t.row.bloodied ? "#e5483a" : "#36c26b"; Behavior on width { NumberAnimation { duration: Theme.durationSlow } } Behavior on color { ColorAnimation { duration: Theme.durationSlow } } }
            Rectangle { visible: bar.numbers && t.row.temp > 0; x: life.width; height: parent.height; radius: height / 2; width: bar.numbers ? parent.width * t.row.temp / bar.most : 0; color: "#3d9bff" } }
        Txt { visible: bar.numbers; anchors.centerIn: parent; font { pixelSize: Math.max(1, t.cell * 0.165); weight: Font.Bold } style: Text.Outline; styleColor: "#a0000000"; text: bar.numbers ? t.row.hp + "/" + t.row.max + (t.row.temp ? " +" + t.row.temp : "") : "" }
    }
    Glyph { visible: t.row.hidden && t.dm && !t.view.calm; name: "noeye"; width: t.cell * 0.34; height: width; x: t.width - width; y: 0; color: "white" }
    Txt { id: up; anchors.horizontalCenter: parent.horizontalCenter; opacity: 0; font { pixelSize: Math.max(1, t.cell * 0.5); weight: Font.Black } style: Text.Outline; styleColor: "black"
        ParallelAnimation { id: rise; NumberAnimation { target: up; property: "y"; from: 0; to: -t.cell * 1.1; duration: 1100; easing.type: Easing.OutCubic } SequentialAnimation { NumberAnimation { target: up; property: "opacity"; to: 1; duration: 80 } PauseAnimation { duration: 520 } NumberAnimation { target: up; property: "opacity"; to: 0; duration: 500 } } } }
}
