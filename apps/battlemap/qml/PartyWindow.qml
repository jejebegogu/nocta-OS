// Was die Party am Fernseher sieht: nur die Map. Keine Tabs, keine Zahlen der Gegner, keine Notizen
import QtQuick
import QtQuick.Window
import Nocta.Design
Window {
    id: p
    width: 1280; height: 720; color: "black"; title: qsTr("Battlemap für die Party")
    readonly property var cam: win.cam
    readonly property real iw: view.info.w || 1
    readonly property real ih: view.info.h || 1
    // Ausschnitt in Bildpunkten der Map: alles, oder was der DM festgehalten hat
    readonly property rect want: cam.mode === "fit" || !cam.w ? Qt.rect(0, 0, iw, ih) : Qt.rect(cam.x, cam.y, cam.w, cam.h)
    readonly property real k: Math.min(width / want.width, height / want.height)
    readonly property rect seen: Qt.rect(want.x + want.width / 2 - width / k / 2, want.y + want.height / 2 - height / k / 2, width / k, height / k)
    readonly property bool full: visibility === Window.FullScreen
    function toggleFull() { full ? showNormal() : showFullScreen() }
    onClosing: win.partyOpen = false

    MapView {
        id: view
        anchors.fill: parent; party: true; mapId: board.live
        property real cx: p.want.x + p.want.width / 2
        property real cy: p.want.y + p.want.height / 2
        zoom: p.k
        shift: Qt.point(p.width / 2 - cx * zoom, p.height / 2 - cy * zoom)
        Behavior on zoom { enabled: p.cam.mode !== "follow"; NumberAnimation { duration: Theme.durationSlow * 2; easing.type: Easing.InOutCubic } }
        Behavior on cx { enabled: p.cam.mode !== "follow"; NumberAnimation { duration: Theme.durationSlow * 2; easing.type: Easing.InOutCubic } }
        Behavior on cy { enabled: p.cam.mode !== "follow"; NumberAnimation { duration: Theme.durationSlow * 2; easing.type: Easing.InOutCubic } }
    }
    Laser { view: view; on: win.laserOn && board.live === board.cur; at: win.laserAt }
    Row { // wer wann dran ist, nur was die Party ohnehin sieht
        visible: board.combat.round > 0 && win.partyOrder; anchors.horizontalCenter: parent.horizontalCenter; y: p.height * 0.018; spacing: p.height * 0.01
        Repeater { model: parent.visible ? board.combat.order.filter(o => o.seen && !o.dead) : []
            Rectangle { required property var modelData; width: p.height * (modelData.turn ? 0.085 : 0.06); height: width; radius: width / 2; color: "#c0101a20"; border { width: modelData.turn ? 4 : 2; color: modelData.turn ? "#ffe08a" : modelData.flag === "enemy" ? "#ff9a80" : Theme.colorAccent }
                Behavior on width { NumberAnimation { duration: Theme.durationNormal } }
                Image { anchors { fill: parent; margins: 4 } source: "image://token/" + parent.modelData.img + "?r"; sourceSize: Qt.size(160, 160); mipmap: true } } } }
    Flow { // Legende der Ringe
        visible: view.scene.legend.length > 0; anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: p.height * 0.018 } spacing: p.height * 0.009
        Repeater { model: view.scene.legend
            Rectangle { required property var modelData; width: lt.implicitWidth + height * 1.5; height: p.height * 0.034; radius: height / 2; color: "#c80b1116"; border { width: 2; color: modelData.c }
                Rectangle { x: parent.height * 0.32; anchors.verticalCenter: parent.verticalCenter; width: parent.height * 0.42; height: width; radius: width / 2; color: parent.modelData.c }
                Txt { id: lt; x: parent.height * 0.95; anchors.verticalCenter: parent.verticalCenter; text: parent.modelData.n; font { pixelSize: Math.max(1, parent.height * 0.52); weight: Font.DemiBold } } } } }
    Rectangle { // Vorhang
        anchors.fill: parent; color: "black"; opacity: win.curtain || !board.live ? 1 : 0; visible: opacity > 0
        Behavior on opacity { enabled: !win.curtain; NumberAnimation { duration: Theme.durationSlow * 2 } } // zu: sofort
        Image { anchors.fill: parent; fillMode: Image.PreserveAspectFit; visible: board.curtainImg !== ""; source: board.curtainImg ? board.assetUrl(board.curtainImg) : ""; asynchronous: true } }
    MouseArea { anchors.fill: parent; cursorShape: Qt.BlankCursor; onDoubleClicked: p.toggleFull() }
    Shortcut { sequences: ["F11", "F"]; onActivated: p.toggleFull() }
    Shortcut { sequence: "Escape"; enabled: p.full; onActivated: p.showNormal() }
}
