// Grund für Bausteine: Reihe, die umbricht, mit Eingabe am Ende und Summe rechts
import QtQuick
import Nocta.Design
import "Model.js" as M
Rectangle {
    id: b
    property string path
    property string total
    property var why: null // Funktion: woher die Summe kommt
    property alias near: hh.hovered
    default property alias kids: flow.data
    property bool busy
    implicitHeight: Math.max(32, flow.implicitHeight + 8); radius: 9
    color: hh.hovered ? "#1affffff" : "#13ffffff"
    border { width: 1; color: busy ? Theme.colorFocusRing : "transparent" }
    HoverHandler { id: hh }
    Flow { id: flow; x: 4; y: 5; width: b.width - 8 - (tot.visible ? tot.implicitWidth + 12 : 0); spacing: 4 }
    Txt { id: tot; visible: b.total !== ""; text: b.total; font.weight: Font.Bold; color: Theme.colorAccent; anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter } HoverHandler { id: th } Why { on: th.hovered && !!b.why; what: b.why } }
    Node { node: { Doc.srev; return Doc.open ? M.nodeOf(b.path) : "" } near: hh.hovered || b.busy; linkable: false }
}
