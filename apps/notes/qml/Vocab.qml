// Vokabeln üben: Karten aus den ausgefüllten Zeilen der Vokabelseiten, beide Seiten in deiner
// Handschrift. ✕ legt die Karte wieder nach hinten, – auf den Extrastapel, ✓ auf den fertigen.
import QtQuick
import Nocta.Design
import Nocta.Notes

Rectangle {
    id: v
    property var canvas
    anchors.fill: parent; visible: false; z: 60
    color: "#F6182229"
    property var cards: ({})        // id → {page, front, back}
    property var main: []
    property var later: []
    property var done: []
    property var turned: ({})       // id → true: Rückseite zuerst
    property string deck: "main"
    property bool back: false       // gerade umgedreht
    property bool busy: false
    readonly property var pile: deck === "main" ? main : later
    readonly property string topCard: pile.length ? pile[0] : ""
    readonly property int total: main.length + later.length + done.length

    function open() {
        const list = canvas.vocabCards(), map = {}
        for (const c of list) map[c.id] = c
        cards = map
        const s = canvas.vocabState(), have = (a) => (a || []).filter(id => map[id])
        later = have(s.later); done = have(s.done)
        const known = new Set([...later, ...done, ...have(s.main)])
        main = have(s.main).concat(list.map(c => c.id).filter(id => !known.has(id)))
        const t = {}; for (const id of (s.turned || [])) if (map[id]) t[id] = true
        turned = t
        deck = "main"; back = false; busy = false; fly.stop(); card.home()
        visible = true; forceActiveFocus(); appear.restart()
    }
    function close() { save(); visible = false }
    function save() { canvas.setVocabState({ main: main, later: later, done: done, turned: Object.keys(turned) }) }
    function flip() { if (topCard && !busy) back = !back }
    // where: wrong, later, done
    function sort(where) {
        if (!topCard || busy) return
        busy = true; fly.where = where
        const p = where === "done" ? donePile : where === "later" ? laterPile : null
        fly.tx = p ? p.mapToItem(stage, p.width / 2, p.height / 2).x - stage.width / 2 : 0
        fly.ty = p ? p.mapToItem(stage, p.width / 2, p.height / 2).y - card.baseY - card.height / 2 : -46
        fly.restart()
    }
    function settle(where) {
        const id = topCard, rest = pile.slice(1)
        if (where === "wrong" || (where === "later" && deck === "later")) { if (deck === "main") main = rest.concat([id]); else later = rest.concat([id]) }
        else {
            if (deck === "main") main = rest; else later = rest
            if (where === "done") done = done.concat([id]); else later = later.concat([id])
        }
        back = false; busy = false; card.home(); save()
    }
    function together() { main = main.concat(later, done); later = []; done = []; deck = "main"; back = false; save() }
    function turnAll() { const t = {}; for (const id in cards) if (!turned[id]) t[id] = true; turned = t; back = false; save() }
    function mixSides() { const t = {}; for (const id in cards) if (Math.random() < 0.5) t[id] = true; turned = t; back = false; save() }
    function resetSides() { turned = {}; back = false; save() }

    NumberAnimation { id: appear; target: v; property: "opacity"; from: 0; to: 1; duration: Theme.durationNormal }
    Keys.onEscapePressed: close()
    Keys.onSpacePressed: flip()
    Keys.onPressed: (e) => { if (e.key === Qt.Key_1 || e.key === Qt.Key_Left) sort("wrong"); else if (e.key === Qt.Key_2 || e.key === Qt.Key_Down) sort("later"); else if (e.key === Qt.Key_3 || e.key === Qt.Key_Right) sort("done"); else return; e.accepted = true }
    Rectangle { visible: device.android; anchors.fill: parent; anchors.margins: -400; color: Theme.colorSurfaceSunken }
    MouseArea { anchors.fill: parent; hoverEnabled: true; onWheel: (w) => w.accepted = true }

    component Face: Rectangle {
        property string cardId
        property bool rear: false
        readonly property var c: v.cards[cardId] || null
        radius: 18; clip: true
        color: c ? v.canvas.pageStyle(c.page).paper : "#ffffff"
        border.width: 1; border.color: Theme.colorEdgeLight
        PageThumb {
            anchors.centerIn: parent; width: 2 * Math.round(parent.width * 0.47); height: 2 * Math.round(width * ratio / 2)
            canvas: v.canvas; page: parent.c ? parent.c.page : -1
            part: parent.c ? (rear !== !!v.turned[cardId] ? parent.c.back : parent.c.front) : Qt.rect(0, 0, 0, 0)
            readonly property bool rear: parent.rear
            readonly property string cardId: parent.cardId
        }
    }
    component Pile: Item {
        id: p
        property var ids: []
        property string label
        property string icon
        property color tone
        width: 170; height: 170
        Repeater { // Kanten der Karten darunter
            model: Math.min(3, Math.max(0, p.ids.length - 1))
            delegate: Rectangle { required property int index; x: 8 + (index + 1) * 3; y: 6 + (index + 1) * 4; width: 150; height: 92; radius: 12; color: Qt.darker("#dfe5e6", 1.12 + index * 0.12); z: -index - 1 }
        }
        Rectangle { visible: !p.ids.length; x: 8; y: 6; width: 150; height: 92; radius: 12; color: "transparent"; border.width: 1.5; border.color: Theme.colorBorderStrong
            Icon { anchors.centerIn: parent; name: p.icon; color: Theme.colorTextDisabled; width: 30; height: 30 } }
        Face { visible: p.ids.length > 0; x: 8; y: 6; width: 150; height: 92; radius: 12; cardId: p.ids.length ? p.ids[p.ids.length - 1] : "" }
        Rectangle {
            x: 146; y: -6; width: Math.max(26, n.implicitWidth + 14); height: 26; radius: 13; color: p.tone; visible: p.ids.length > 0
            Text { id: n; anchors.centerIn: parent; text: p.ids.length; color: "#10181D"; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Bold }
        }
        Label { x: 8; y: 120; width: 150; horizontalAlignment: Text.AlignHCenter; text: p.label; color: Theme.colorTextSecondary }
    }

    // Kopf mit Zähler
    Item {
        id: head
        width: parent.width; height: 74
        IconButton { icon: "back"; tip: qsTr("Zurück zum Notizbuch"); x: 12; anchors.verticalCenter: parent.verticalCenter; onClicked: v.close() }
        Column {
            anchors.centerIn: parent; spacing: 6
            Text { anchors.horizontalCenter: parent.horizontalCenter; text: qsTr("%1 von %2 geschafft").arg(v.done.length).arg(v.total); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
            Rectangle {
                width: Math.min(260, v.width - 150); height: 6; radius: 3; color: Theme.colorSurfaceSunken
                Rectangle { height: 6; radius: 3; color: Theme.colorAccent; width: v.total ? parent.width * v.done.length / v.total : 0; Behavior on width { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } } }
            }
        }
        Label { anchors { right: parent.right; rightMargin: 22; verticalCenter: parent.verticalCenter } visible: v.width > 600; dim: true; text: v.deck === "later" ? qsTr("Extrastapel: noch %1").arg(v.later.length) : qsTr("Noch %1 im Stapel").arg(v.main.length) }
    }
    Item {
        id: stage
        anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: tools.top }
        readonly property real cardW: height > width ? Math.min(760, width - 40) : Math.min(540, width - 420 > 300 ? width - 420 : width - 40)
        Repeater { // Rest des Stapels
            model: Math.min(3, Math.max(0, v.pile.length - 1))
            delegate: Rectangle { required property int index; width: card.width - (index + 1) * 18; height: card.height; radius: 18; x: (stage.width - width) / 2; y: card.baseY + (index + 1) * 9; z: -index - 1; color: Qt.darker("#dfe5e6", 1.1 + index * 0.16); border.width: 1; border.color: Theme.colorEdgeDark }
        }
        Item {
            id: card
            readonly property real baseY: Math.max(10, (stage.height - height) / 2 - 56)
            width: stage.cardW; height: Math.min(width * 0.56, stage.height - 150)
            property real dx: 0
            property real dy: 0
            x: (stage.width - width) / 2 + dx; y: baseY + dy
            visible: v.topCard !== ""
            property real angle: v.back ? 180 : 0
            Behavior on angle { enabled: !v.busy; NumberAnimation { duration: Theme.durationSlow * 1.4; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
            function home() { dx = 0; dy = 0; scale = 1; opacity = 1; rotation = 0; z = 0 }
            transform: Rotation { origin.x: card.width / 2; origin.y: card.height / 2; axis { x: 0; y: 1; z: 0 } angle: card.angle }
            Face { anchors.fill: parent; cardId: v.topCard; visible: card.angle < 90 }
            Face { anchors.fill: parent; cardId: v.topCard; rear: true; visible: card.angle >= 90; transform: Rotation { origin.x: card.width / 2; axis { x: 0; y: 1; z: 0 } angle: 180 } }
            MouseArea { anchors.fill: parent; onClicked: v.flip() }
            Accessible.role: Accessible.Button; Accessible.name: qsTr("Karte umdrehen")
        }
        SequentialAnimation {
            id: fly
            property string where
            property real tx
            property real ty
            ParallelAnimation {
                NumberAnimation { target: card; property: "dx"; to: fly.tx; duration: Theme.durationSlow; easing.type: Easing.InOutCubic }
                NumberAnimation { target: card; property: "dy"; to: fly.ty; duration: Theme.durationSlow; easing.type: Easing.InOutCubic }
                NumberAnimation { target: card; property: "scale"; to: fly.where === "wrong" ? 0.9 : 150 / card.width; duration: Theme.durationSlow; easing.type: Easing.InOutCubic }
                NumberAnimation { target: card; property: "rotation"; to: fly.where === "done" ? 8 : fly.where === "later" ? -8 : 0; duration: Theme.durationSlow }
            }
            // Falsch: Karte taucht hinter dem Stapel ab
            PropertyAction { target: card; property: "z"; value: fly.where === "wrong" ? -10 : 0 }
            NumberAnimation { target: card; property: "dy"; to: fly.where === "wrong" ? 24 : fly.ty; duration: fly.where === "wrong" ? Theme.durationNormal : 0 }
            ScriptAction { script: v.settle(fly.where) }
        }
        Column {
            anchors.centerIn: parent; visible: v.topCard === ""; spacing: 14
            Icon { anchors.horizontalCenter: parent.horizontalCenter; width: 60; height: 60; name: v.total ? "check" : "cards"; color: Theme.colorAccent }
            Text {
                anchors.horizontalCenter: parent.horizontalCenter; horizontalAlignment: Text.AlignHCenter; color: Theme.colorTextPrimary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold
                text: !v.total ? qsTr("Noch keine Karten") : v.later.length ? qsTr("Stapel durch") : qsTr("Alles geschafft")
            }
            Label { anchors.horizontalCenter: parent.horizontalCenter; visible: !v.total; dim: true; text: qsTr("Schreib auf der Vokabelseite links das Wort und rechts die Übersetzung.") }
            TextButton { anchors.horizontalCenter: parent.horizontalCenter; visible: v.later.length > 0; label: qsTr("Extrastapel üben"); main: true; onClicked: v.deck = "later" }
            TextButton { anchors.horizontalCenter: parent.horizontalCenter; visible: v.total > 0; label: qsTr("Alles auf einen Stapel"); onClicked: v.together() }
        }
        Pile { id: laterPile; ids: v.later; icon: "minus"; label: qsTr("Unsicher"); tone: Theme.colorWarning; anchors { left: parent.left; leftMargin: 20; bottom: parent.bottom; bottomMargin: v.width < 900 ? 70 : 20 } z: -5 }
        TextButton {
            visible: v.later.length > 0; anchors { horizontalCenter: laterPile.horizontalCenter; bottom: laterPile.top; bottomMargin: 14 }
            label: v.deck === "later" ? qsTr("Zum Hauptstapel") : qsTr("Diesen Stapel üben")
            onClicked: if (!v.busy) { v.back = false; v.deck = v.deck === "later" ? "main" : "later" }
        }
        Pile { id: donePile; ids: v.done; icon: "check"; label: qsTr("Richtig"); tone: Theme.colorAccent; anchors { right: parent.right; rightMargin: 20; bottom: parent.bottom; bottomMargin: v.width < 900 ? 70 : 20 } z: -5 }
        Row {
            anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 14 }
            spacing: 22; visible: v.topCard !== ""
            Repeater {
                model: [{ w: "wrong", icon: "close", tone: Theme.colorDanger, name: qsTr("Falsch, wieder nach hinten") }, { w: "later", icon: "minus", tone: Theme.colorWarning, name: qsTr("Unsicher, auf den Extrastapel") }, { w: "done", icon: "check", tone: Theme.colorAccent, name: qsTr("Richtig") }]
                delegate: Rectangle {
                    required property var modelData
                    width: 68; height: 68; radius: 34; color: bm.containsMouse ? modelData.tone : Qt.rgba(1, 1, 1, 0.08); border.width: 2; border.color: modelData.tone
                    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                    scale: bm.pressed ? 0.88 : bm.containsMouse ? 1.07 : 1
                    Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                    Icon { anchors.centerIn: parent; width: 32; height: 32; name: modelData.icon; color: bm.containsMouse ? "#10181D" : modelData.tone }
                    MouseArea { id: bm; anchors.fill: parent; hoverEnabled: true; onClicked: v.sort(modelData.w) }
                    Accessible.role: Accessible.Button; Accessible.name: modelData.name
                }
            }
        }
    }
    Flow {
        id: tools
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 16 }
        width: Math.min(parent.width - 24, 670); spacing: 10
        TextButton { icon: "stack"; label: qsTr("Alles auf einen Stapel"); enabled: v.later.length + v.done.length > 0 && !v.busy; onClicked: v.together() }
        TextButton { icon: "swap"; label: qsTr("Umdrehen"); enabled: v.total > 0 && !v.busy; onClicked: v.turnAll() }
        TextButton { icon: "shuffle"; label: qsTr("Mischen"); enabled: v.total > 0 && !v.busy; onClicked: v.mixSides() }
        TextButton { icon: "undo"; label: qsTr("Zurücksetzen"); enabled: Object.keys(v.turned).length > 0 && !v.busy; onClicked: v.resetSides() }
    }
}
