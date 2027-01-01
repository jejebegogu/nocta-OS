// Status wählen: fertige Liste, eigene mit Namen und Farbe, auf Wunsch mit Ablauf
import QtQuick
import Nocta.Design
Rectangle {
    id: s
    property var ids: []
    property color tone: "#a347ff"
    property int rounds: 0
    readonly property var now: { const o = {}; for (const x of (visible && board.focus.kind === "tokens" && board.focus.first.st) || []) o[x.n] = x; return o }
    visible: ids.length > 0; anchors.fill: parent; color: Theme.colorOverlay
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onClicked: s.ids = []; onWheel: e => e.accepted = true }
    Card { anchors.centerIn: parent; width: 560; height: c.height + 36
        Column { id: c; x: 18; y: 18; width: parent.width - 36; spacing: 14
            Row { width: parent.width; Txt { width: parent.width - 30; height: 28; text: qsTr("Status und Effekte"); font { pixelSize: 17; weight: Font.DemiBold } } IconBtn { name: "x"; tip: qsTr("Schließen"); onHit: s.ids = [] } }
            Row { spacing: 10
                Txt { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Läuft ab nach"); color: Theme.colorTextSecondary }
                Segments { value: s.rounds; onPick: k => s.rounds = k; rows: [{ k: 0, n: qsTr("nie") }, { k: 1, n: "1" }, { k: 2, n: "2" }, { k: 3, n: "3" }, { k: 5, n: "5" }, { k: 10, n: "10" }] }
                Field { width: 54; center: true; value: String(s.rounds); onDone: t => s.rounds = Math.max(0, Math.min(9999, parseInt(t) || 0)) }
                Txt { anchors.verticalCenter: parent.verticalCenter; text: qsTr("Runden"); color: Theme.colorTextSecondary } }
            Flow { width: parent.width; spacing: 7
                Repeater { model: board.statuses
                    Rectangle { id: r; required property var modelData; readonly property bool on: !!s.now[modelData.n]
                        width: tx.implicitWidth + 38; height: 30; radius: 15; color: on ? Qt.alpha(modelData.c, 0.35) : m.containsMouse ? "#22ffffff" : "#12ffffff"; border { width: on ? 2 : 1; color: on ? modelData.c : "transparent" }
                        Rectangle { x: 11; anchors.verticalCenter: parent.verticalCenter; width: 10; height: 10; radius: 5; color: r.modelData.c }
                        Txt { id: tx; x: 27; height: 30; text: r.modelData.n }
                        MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; acceptedButtons: Qt.LeftButton | Qt.RightButton
                            onClicked: e => { win.calm(); if (e.button === Qt.RightButton) { if (r.modelData.own) board.forgetOwn(r.modelData.n) } else board.setStatus(s.ids, r.modelData.n, r.modelData.c, s.rounds, !r.on) } }
                        Tip { on: m.containsMouse && r.modelData.own; text: qsTr("Rechtsklick vergisst diesen eigenen Status") } } } }
            Rectangle { width: parent.width; height: 1; color: Theme.colorDivider }
            Row { spacing: 8
                Field { id: own; width: 250; placeholder: qsTr("Eigener Status, z. B. Verflucht"); onEnter: s.add() }
                Rectangle { width: 30; height: 30; radius: 15; color: s.tone; border { width: 2; color: "white" } }
                Btn { text: qsTr("Hinzufügen"); enabled: own.text.trim() !== ""; kind: "primary"; onHit: s.add() } }
            Swatches { width: parent.width; value: s.tone; onPick: x => s.tone = x } } }
    function add() { if (own.text.trim() === "") return; board.setStatus(ids, own.text, String(tone), rounds, true); own.text = "" }
}
