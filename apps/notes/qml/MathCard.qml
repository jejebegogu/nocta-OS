// Karte zu einer Rechnung: zeigt, was gelesen wurde (änderbar), und schreibt das Ergebnis aufs Blatt.
// Dazu das Schild, das nach dem Ausfüllen kurz sagt, was gerechnet wurde.
import QtQuick
import Nocta.Design

Item {
    id: m
    property var canvas
    property rect spot
    property alias card: card
    property alias pill: pill
    readonly property var got: card.visible ? canvas.mathPreview(line.text) : ({ ok: false, text: "", error: "" })
    anchors.fill: parent
    function show(text, box) { pill.visible = false; spot = box; line.text = text; card.visible = true; line.forceActiveFocus() }
    function close() { if (!card.visible) return; card.visible = false; canvas.forceActiveFocus() }
    property string open: "" // angebotene Gleichung, noch nicht hingeschrieben
    function said(text, box) { open = ""; spot = box; note.text = text; pill.visible = true; fade.restart() }
    function offer(line, text, box) { said(text, box); open = line }
    function write(replace) { if (!got.ok) return; const t = line.text; close(); canvas.mathWrite(t, replace) }

    MouseArea { anchors.fill: parent; visible: card.visible; acceptedButtons: Qt.AllButtons; onPressed: m.close(); onWheel: (w) => w.accepted = true }
    Item {
        id: card
        visible: false
        width: 316; height: col.implicitHeight + 28
        x: Math.max(12, Math.min(m.width - width - 12, m.spot.x + m.spot.width / 2 - width / 2))
        y: m.spot.y + m.spot.height + 22 + height < m.height ? m.spot.y + m.spot.height + 22 : Math.max(12, m.spot.y - height - 22)
        onVisibleChanged: if (visible) grow.restart()
        NumberAnimation { id: grow; target: card; property: "scale"; from: 0.92; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        Glass { canvas: m.canvas; radius: Theme.radiusXl }
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
        Column {
            id: col
            x: 16; y: 14; width: parent.width - 32; spacing: 12
            Item { width: parent.width; height: 26
                Label { text: qsTr("Rechnung"); font.weight: Font.DemiBold; anchors.verticalCenter: parent.verticalCenter }
                IconButton { icon: "close"; iconSize: 16; width: 28; height: 28; tip: qsTr("Schließen"); anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; onClicked: m.close() } }
            NTextField {
                id: line
                width: parent.width; height: 40; font.pixelSize: Theme.fontSizeTitle; font.family: Theme.fontFamilyMono
                Accessible.name: qsTr("Gelesene Rechnung")
                Keys.onReturnPressed: m.write(false); Keys.onEnterPressed: m.write(false); Keys.onEscapePressed: m.close()
            }
            Label { width: parent.width; wrapMode: Text.Wrap; text: m.got.ok ? m.got.text : m.got.error; font.pixelSize: m.got.ok ? Theme.fontSizeTitle : Theme.fontSizeBody; color: m.got.ok ? Theme.colorAccent : Theme.colorTextSecondary }
            Row {
                spacing: 8
                TextButton { enabled: m.got.ok; main: true; label: qsTr("Dazuschreiben"); onClicked: m.write(false) }
                TextButton { enabled: m.got.ok; label: qsTr("Ersetzen"); onClicked: m.write(true) }
            }
        }
    }
    Item {
        id: pill
        visible: false
        width: Math.min(m.width - 24, note.implicitWidth + 58 + (put.visible ? put.width + 8 : 0)); height: 36
        // Rechts neben dem Ergebnis, dort steht noch nichts; am Rand darunter
        readonly property bool beside: m.spot.x + m.spot.width + 26 + width < m.width - 24
        x: beside ? m.spot.x + m.spot.width + 26 : Math.max(12, m.width - width - 24)
        y: beside ? m.spot.y + (Math.min(m.spot.height, 60) - height) / 2 : m.spot.y + m.spot.height + 14
        Connections { target: m.canvas; function onPointerChanged() { if (m.canvas.busy) pill.visible = false } } // geht weiter: aus dem Weg
        SequentialAnimation {
            id: fade
            NumberAnimation { target: pill; property: "opacity"; from: 0; to: 1; duration: Theme.durationNormal }
            PauseAnimation { duration: m.open ? 9000 : 3600 }
            NumberAnimation { target: pill; property: "opacity"; to: 0; duration: Theme.durationNormal }
            PropertyAction { target: pill; property: "visible"; value: false }
        }
        Glass { canvas: m.canvas; radius: 18 }
        Label { id: note; x: 16; width: parent.width - 54 - (put.visible ? put.width + 8 : 0); elide: Text.ElideRight; anchors.verticalCenter: parent.verticalCenter }
        TextButton { id: put; visible: m.open !== ""; label: qsTr("Hinschreiben"); height: 28; anchors { right: parent.right; rightMargin: 39; verticalCenter: parent.verticalCenter }
            onClicked: { pill.visible = false; m.canvas.mathWrite(m.open, false) } }
        IconButton { icon: "gel"; iconSize: 15; width: 28; height: 28; tip: qsTr("Falsch gelesen, ändern"); anchors { right: parent.right; rightMargin: 5; verticalCenter: parent.verticalCenter }
            onClicked: { pill.visible = false; if (m.open) m.show(m.open, m.spot); else m.canvas.mathCorrect() } }
    }
}
