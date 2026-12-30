// Macht das umgebende Element zu einem Knoten: anspringbar, im Link-Modus anklickbar und, bei Feldern, mit Kette und Nummern
import QtQuick
import Nocta.Design
import "Model.js" as M
Item {
    id: n
    property string node
    property string path
    property bool field: true         // false: Eintrag, der seine Zeichen selbst zeigt
    property bool linkable: true
    property real radius: 9
    property bool near: false         // Maus oder Fokus auf dem Feld
    property bool outside: false      // Zeichen neben statt auf dem Feld
    property string held
    anchors.fill: parent
    z: 5
    Component.onCompleted: { held = node; Doc.reg(node, n) }
    Component.onDestruction: Doc.unreg(held, n)
    onNodeChanged: { Doc.unreg(held, n); held = node; Doc.reg(node, n) }
    function flash() { glow.restart() }
    Rectangle {
        anchors { fill: parent; margins: -2 } radius: n.radius + 2; color: "transparent"
        border { width: 3; color: Theme.colorAccent } opacity: 0; visible: opacity > 0
        SequentialAnimation on opacity { id: glow; running: false; NumberAnimation { to: 0.95; duration: 120 } PauseAnimation { duration: 700 } NumberAnimation { to: 0; duration: 700; easing.type: Easing.OutCubic } }
    }
    // Zeichen und Kette auf der rechten Kante
    Row {
        visible: n.field && (!Doc.link || Doc.link.id === n.node)
        spacing: 2; z: 3
        x: n.outside ? n.width + 4 : n.width - width + 5
        y: n.height > 26 && !n.outside ? -9 : (n.height - height) / 2
        Rectangle {
            visible: (n.near || cm.containsMouse || !!Doc.link && Doc.link.id === n.node) && n.node !== ""
            width: 20; height: 20; radius: 10; color: cm.containsMouse ? Theme.colorAccent : "#22313c"; border { width: 1; color: Theme.colorAccent }
            Glyph { anchors.centerIn: parent; width: 13; height: 13; name: "link"; color: cm.containsMouse ? Theme.colorTextOnAccent : Theme.colorAccent }
            MouseArea { id: cm; anchors { fill: parent; margins: -2 } hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: Doc.top.linkMenu(n.node, n) }
            Tip { on: cm.containsMouse; text: "Add a source: website or an entry" }
        }
        Loader { active: n.field && n.node !== ""; sourceComponent: Marks { node: n.node; path: n.path; floating: true } }
    }
    Loader {
        anchors.fill: parent; z: 10
        active: !!Doc.link && n.linkable && n.node !== ""
        sourceComponent: Item {
            readonly property bool me: Doc.link && Doc.link.id === n.node
            readonly property bool linked: { Doc.srev; return !!Doc.link && (Doc.link.senses ? M.inSenses(n.node) : !!M.linkBetween(Doc.link.id, n.node)) }
            readonly property bool ok: !me && !!Doc.link && (n.field ? !Doc.link.senses : named && !(Doc.link.senses && M.listOf(n.node) === "senses") && !within)
            readonly property bool named: { Doc.srev; const e = M.byId(n.node); return !!e && !!e.name }
            // Das Feld, um das es geht, liegt in diesem Eintrag: nicht verdecken
            readonly property bool within: !!Doc.link && Doc.link.id.indexOf("f:" + n.node + ".") === 0
            Rectangle {
                anchors { fill: parent; margins: -2 } radius: n.radius + 2; visible: parent.me || parent.ok
                color: parent.ok && lm.containsMouse ? Qt.alpha(Theme.colorAccent, 0.16) : "transparent"
                border { width: parent.me || parent.linked || !n.field || lm.containsMouse ? 2 : 1; color: parent.me ? Theme.colorDanger : Qt.alpha(Theme.colorAccent, n.field && !parent.linked && !lm.containsMouse ? 0.38 : parent.linked ? 1 : 0.75) }
            }
            MouseArea { id: lm; anchors.fill: parent; enabled: parent.ok; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; readonly property bool hot: containsMouse && enabled; onHotChanged: Doc.linkHot += hot ? 1 : -1; Component.onDestruction: if (hot) Doc.linkHot--; onClicked: e => Doc.top.linkHit(n.node, e.modifiers & Qt.ControlModifier) }
        }
    }
}
