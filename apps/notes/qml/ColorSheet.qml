// Farbe wählen: Feld und Regler, Hex-Eingabe, Vorschläge und eine Hex-Tabelle
import QtQuick
import Nocta.Design

Sheet {
    id: s
    title: qsTr("Farbe")
    cardWidth: 480
    property color color: "#1c2733"
    property real hue: 0
    property real sat: 0
    property real val: 0
    property var done: null      // Rückruf mit der Farbe als "#rrggbb"
    property bool saving: false  // Knopf „Speichern“ zeigen
    property var recent: []
    readonly property var suggestions: ["#1c2733", "#1f3a93", "#2a6fdb", "#2a9d8f", "#2e8b57", "#c0392b", "#e0567a", "#8a4fd3", "#d9822b", "#7a4a2b", "#6b7780", "#ffffff",
        "#ffe14d", "#9cf06b", "#7fe3ff", "#ff9ecb", "#ffb861", "#c9a6ff"]
    function hex(c) { const h = (v) => ("0" + Math.round(v * 255).toString(16)).slice(-2); return "#" + h(c.r) + h(c.g) + h(c.b) }
    function start(c, cb, save) { set(c); done = cb; saving = !!save; open() }
    function set(c) { const q = Qt.color(c); if (q.hsvHue >= 0) hue = q.hsvHue; sat = q.hsvSaturation; val = q.hsvValue; color = q }
    function mix() { color = Qt.hsva(hue, sat, val, 1) }
    // Tabelle: eine Zeile Grau, darunter Farbtöne von hell nach dunkel
    readonly property var table: {
        const out = []
        for (let i = 0; i < 12; i++) out.push(hex(Qt.rgba(1 - i / 11, 1 - i / 11, 1 - i / 11, 1)))
        for (const [st, vl] of [[0.22, 1], [0.45, 1], [0.7, 0.98], [0.9, 0.9], [0.95, 0.7], [0.9, 0.5], [0.85, 0.32]])
            for (let i = 0; i < 12; i++) out.push(hex(Qt.hsva(i / 12, st, vl, 1)))
        return out
    }

    Row {
        width: parent.width; spacing: 14
        Rectangle { // Sättigung nach rechts, Helligkeit nach oben
            id: field
            width: parent.width - 34; height: 170; radius: Theme.radiusMd; clip: true
            color: Qt.hsva(s.hue, 1, 1, 1)
            Rectangle { anchors.fill: parent; radius: parent.radius; gradient: Gradient { orientation: Gradient.Horizontal; GradientStop { position: 0; color: "#ffffffff" } GradientStop { position: 1; color: "#00ffffff" } } }
            Rectangle { anchors.fill: parent; radius: parent.radius; gradient: Gradient { GradientStop { position: 0; color: "#00000000" } GradientStop { position: 1; color: "#ff000000" } } }
            Rectangle { x: s.sat * parent.width - 10; y: (1 - s.val) * parent.height - 10; width: 20; height: 20; radius: 10; color: s.color; border.width: 3; border.color: "#ffffff" }
            MouseArea {
                anchors.fill: parent; preventStealing: true
                function go(m) { s.sat = Math.max(0, Math.min(1, m.x / width)); s.val = 1 - Math.max(0, Math.min(1, m.y / height)); s.mix() }
                onPressed: (m) => go(m); onPositionChanged: (m) => go(m)
            }
        }
        Rectangle {
            width: 20; height: 170; radius: 10
            gradient: Gradient { GradientStop { position: 0; color: "#ff0000" } GradientStop { position: 0.167; color: "#ffff00" } GradientStop { position: 0.333; color: "#00ff00" } GradientStop { position: 0.5; color: "#00ffff" } GradientStop { position: 0.667; color: "#0000ff" } GradientStop { position: 0.833; color: "#ff00ff" } GradientStop { position: 1; color: "#ff0000" } }
            Rectangle { x: -3; y: s.hue * parent.height - 5; width: 26; height: 10; radius: 5; color: Qt.hsva(s.hue, 1, 1, 1); border.width: 2; border.color: "#ffffff" }
            MouseArea { anchors.fill: parent; anchors.margins: -6; preventStealing: true
                function go(m) { s.hue = Math.max(0, Math.min(0.9999, (m.y - 6) / 170)); s.mix() }
                onPressed: (m) => go(m); onPositionChanged: (m) => go(m) }
        }
    }
    Row {
        spacing: 12
        Rectangle { width: 54; height: 34; radius: Theme.radiusMd; color: s.color; border.width: 1; border.color: Theme.colorEdgeLight }
        NTextField {
            id: code
            width: 130; height: 34; font.family: Theme.fontFamilyMono
            committedText: s.hex(s.color)
            Accessible.name: qsTr("Hex-Wert")
            onTextEdited: { const t = text.trim().replace(/^#?/, "#"); if (/^#([0-9a-f]{6}|[0-9a-f]{3})$/i.test(t)) s.set(t) }
            onCommitted: text = Qt.binding(() => s.hex(s.color))
        }
        Label { visible: s.width > 440; dim: true; text: qsTr("Hex-Wert eintippen oder unten wählen"); anchors.verticalCenter: parent.verticalCenter }
    }
    component Swatches: Flow {
        property var list: []
        width: parent.width; spacing: 6
        Repeater {
            model: parent.list
            delegate: Rectangle {
                required property var modelData
                width: 30; height: 30; radius: 15; color: modelData
                border.width: s.hex(s.color) === modelData ? 3 : 1; border.color: s.hex(s.color) === modelData ? Theme.colorAccent : Theme.colorEdgeLight
                scale: sm.pressed ? 0.88 : sm.containsMouse ? 1.12 : 1
                Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                MouseArea { id: sm; anchors.fill: parent; hoverEnabled: true; onClicked: s.set(modelData) }
            }
        }
    }
    Label { dim: true; text: qsTr("Vorschläge") }
    Swatches { list: s.suggestions }
    Label { dim: true; text: qsTr("Zuletzt benutzt"); visible: s.recent.length > 0 }
    Swatches { list: s.recent; visible: s.recent.length > 0 }
    Item {
        width: parent.width; height: 18
        Label { dim: true; text: qsTr("Hex-Tabelle") }
        Label { dim: true; anchors.right: parent.right; font.family: Theme.fontFamilyMono; text: tableArea.over || s.hex(s.color) }
    }
    Grid {
        id: tableGrid
        width: parent.width; columns: 12; spacing: 2
        Repeater {
            model: s.table
            delegate: Rectangle {
                required property var modelData
                width: (tableGrid.width - 22) / 12; height: 24; radius: 4; color: modelData
                border.width: s.hex(s.color) === modelData ? 2 : 0; border.color: "#ffffff"
            }
        }
        MouseArea {
            id: tableArea
            parent: tableGrid.parent; x: tableGrid.x; y: tableGrid.y; width: tableGrid.width; height: tableGrid.height
            hoverEnabled: true; preventStealing: true
            property string over: ""
            function at(m) { const c = Math.floor(m.x / width * 12), r = Math.floor(m.y / 26); return s.table[r * 12 + c] || "" }
            onPositionChanged: (m) => { over = at(m); if (pressed && over) s.set(over) }
            onPressed: (m) => { const c = at(m); if (c) s.set(c) }
            onExited: over = ""
        }
    }
    buttons: [
        TextButton { label: qsTr("Abbrechen"); onClicked: s.close() },
        TextButton { label: s.saving ? qsTr("Farbe speichern") : qsTr("Übernehmen"); main: true; onClicked: { const c = s.hex(s.color); s.close(); if (s.done) s.done(c) } }
    ]
}
