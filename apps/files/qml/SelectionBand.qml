// Auswahlrahmen: im leeren Bereich eines Rasters losziehen und alles darunter markieren (D-168).
// Gehört als Kind in eine GridView und liegt hinter den Kacheln. Mit Strg kehrt der Rahmen den
// Zustand der getroffenen Kacheln um, mit Umschalt nimmt er sie dazu. Der Finger blättert weiter.
import QtQuick
import Nocta.Design

MouseArea {
    id: band
    required property GridView view
    required property var files        // FileView
    property bool marking: true   // aus: nur Klicks (Dateiauswahl für eine einzelne Datei)
    property var selection: ({})      // Pfad → true, aktuelle Auswahl des Fensters
    signal picked(var paths)          // neue Auswahl, laufend beim Ziehen

    property bool finger: false
    property bool active: false
    property bool dragged: false      // nach dem Ziehen kommt noch ein Klick, der nicht zählt
    property bool armed: false
    property point start              // im Inhalt des Rasters, bleibt beim Mitlaufen stehen
    property point at                 // im sichtbaren Ausschnitt
    property var before: ({})        // Auswahl vor dem Ziehen (Escape)
    property var base: ({})          // was davon bestehen bleibt
    property int mods: Qt.NoModifier
    property string hitKey: ""

    // Im Inhalt statt im Raster selbst, das sonst jeden Druck der linken Taste vor uns bekommt.
    // Er ist nur so hoch wie seine Kacheln: bis zum unteren Rand ausfüllen
    parent: view.contentItem
    y: view.originY
    width: view.width
    height: Math.max(view.height, view.contentHeight)
    z: -1
    preventStealing: armed

    readonly property real endX: Math.max(0, Math.min(at.x, width))
    readonly property real endY: Math.max(0, Math.min(at.y + view.contentY - view.originY, height))
    // Nahe am Rand läuft die Ansicht mit, je weiter hinaus, desto schneller
    readonly property real edge: !active ? 0 : at.y < 24 ? Math.max(-24, (at.y - 24) / 3) : at.y > view.height - 24 ? Math.min(24, (at.y - view.height + 24) / 3) : 0

    // Liste: Zeile unter der Maus, die der Klick meint; zwischen Kacheln -1
    function rowAt(m) { return view.cellHeight < 60 ? view.indexAt(1, m.y + y) : -1 }

    function cancel() {
        if (!armed && !active) return
        const was = active
        armed = false; active = false
        if (was) picked(before)
    }
    function update() {
        if (!active) return
        const cols = Math.max(1, Math.floor(view.width / view.cellWidth))
        const inset = view.cellHeight < 60 ? 1 : 8 // sichtbare Kachel statt ganzer Zelle, Zeilen der Liste sind fast voll
        const x0 = Math.min(start.x, endX), x1 = Math.max(start.x, endX)
        const y0 = Math.min(start.y, endY), y1 = Math.max(start.y, endY)
        const c0 = Math.max(0, Math.floor((x0 + inset) / view.cellWidth)), c1 = Math.min(cols - 1, Math.floor((x1 - inset) / view.cellWidth))
        const r0 = Math.max(0, Math.floor((y0 + inset) / view.cellHeight)), r1 = Math.floor((y1 - inset) / view.cellHeight)
        const hits = []
        for (let r = r0; r <= r1; r++)
            for (let c = c0; c <= c1; c++) {
                const i = r * cols + c
                if (i >= files.count) break
                const left = c * view.cellWidth + inset, top = r * view.cellHeight + inset
                if (x1 >= left && x0 <= left + view.cellWidth - 2 * inset && y1 >= top && y0 <= top + view.cellHeight - 2 * inset) hits.push(i)
            }
        const key = hits.join()
        if (key === hitKey) return
        hitKey = key
        const s = Object.assign({}, base)
        for (const i of hits) {
            const p = files.get(i, "filePath")
            if ((mods & Qt.ControlModifier) && base[p]) delete s[p]; else s[p] = true
        }
        picked(s)
    }
    onEndXChanged: update()
    onEndYChanged: update()

    onPressed: (m) => {
        finger = m.source === Qt.MouseEventSynthesizedByQt
        dragged = false
        armed = m.button === Qt.LeftButton && !finger
        start = Qt.point(m.x, m.y)
    }
    onPositionChanged: (m) => {
        if (!armed || !marking) return
        at = Qt.point(m.x, m.y + view.originY - view.contentY)
        if (active || Math.hypot(m.x - start.x, m.y - start.y) < Qt.styleHints.startDragDistance) return
        mods = m.modifiers
        before = selection
        base = mods & (Qt.ControlModifier | Qt.ShiftModifier) ? Object.assign({}, selection) : ({})
        hitKey = "-" // auch ohne Treffer einmal melden: hebt die alte Auswahl auf
        view.forceActiveFocus()
        view.currentIndex = -1
        dragged = true; active = true
        update()
    }
    onReleased: { armed = false; active = false }
    onCanceled: { armed = false; active = false }

    Timer {
        interval: 16; repeat: true; running: band.edge !== 0
        onTriggered: band.view.contentY = Math.max(band.view.originY, Math.min(band.view.contentY + band.edge, band.view.originY + Math.max(0, band.view.contentHeight - band.view.height)))
    }

    Rectangle {
        parent: band.view.contentItem
        z: 10 // über den Kacheln
        x: Math.min(band.start.x, band.endX); y: band.y + Math.min(band.start.y, band.endY)
        width: Math.abs(band.endX - band.start.x); height: Math.abs(band.endY - band.start.y)
        radius: Math.min(Theme.radiusSm, width / 2, height / 2)
        color: Qt.rgba(Theme.colorAccent.r, Theme.colorAccent.g, Theme.colorAccent.b, 0.14)
        border.width: 1; border.color: Qt.rgba(Theme.colorAccent.r, Theme.colorAccent.g, Theme.colorAccent.b, 0.7)
        opacity: band.active ? 1 : 0
        visible: opacity > 0
        // Erscheint sofort, verblasst beim Loslassen
        Behavior on opacity { enabled: !band.active; NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    }
}
