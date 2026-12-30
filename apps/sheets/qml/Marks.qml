// Zeichen an einem Knoten: Website, eigene Nummer (blau, Quelle), Nummern seiner Quellen (türkis)
import QtQuick
import Nocta.Design
import "Model.js" as M
Row {
    id: b
    property string node
    property string path       // nur bei Textfeldern: „Insert … here“
    readonly property var info: { Doc.srev; return M.badge(node) }
    property bool floating     // auf dem Rand eines Feldes: eigener dunkler Grund
    spacing: 2
    component Num: Rectangle {
        id: n
        property int num
        property string to
        readonly property bool src: to === ""
        implicitWidth: Math.max(18, t.implicitWidth + 9); implicitHeight: 18; radius: 9
        color: src ? (m.containsMouse ? "#5b9dff" : "#2563c9") : m.containsMouse ? Theme.colorAccent : b.floating ? "#1c2a34" : "transparent"
        border { width: 1.5; color: src ? "#5b9dff" : Theme.colorAccent }
        scale: m.containsMouse ? 1.14 : 1
        Behavior on scale { NumberAnimation { duration: Theme.durationHover } }
        Txt { id: t; anchors.centerIn: parent; text: n.num; font.pixelSize: 11; font.weight: Font.Bold; color: n.src ? "#ffffff" : m.containsMouse ? Theme.colorTextOnAccent : Theme.colorAccent }
        Accessible.role: Accessible.Button; Accessible.name: "Link " + num
        MouseArea {
            id: m; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; acceptedButtons: Qt.LeftButton | Qt.RightButton
            onClicked: e => {
                if (e.button === Qt.RightButton) return Doc.top.menu(n, M.badgeMenu(b.node, n.to, b.path))
                if (!n.src) return Doc.go(n.to)
                const a = M.S().links.filter(l => l.b === b.node).map(l => l.a)
                if (a.length < 2) return Doc.go(a[0])
                Doc.top.pick(n, { items: () => a.map(x => ({ n: M.nodeName(x), k: x })), cb: x => Doc.go(x.k) })
            }
        }
        Tip { on: m.containsMouse; text: n.src ? "Source " + n.num + ": show where it is attached (right click for more)" : "Go to the source (right click for more)" }
    }
    Rectangle {
        visible: !!b.info && b.info.web !== ""
        implicitWidth: 19; implicitHeight: 19; radius: 9.5
        color: wm.containsMouse ? Qt.alpha(Theme.colorAccent, 0.3) : b.floating ? "#1c2a34" : "transparent"
        Glyph { anchors.centerIn: parent; width: 14; height: 14; name: "web"; color: Theme.colorAccent }
        MouseArea { id: wm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: store.openUrl(b.info.web) }
        Tip { on: wm.containsMouse; text: "Open " + (b.info ? b.info.web : "") }
    }
    Num { visible: !!b.info && b.info.src > 0; num: b.info ? b.info.src : 0 }
    Repeater { model: b.info ? b.info.to : []; Num { required property var modelData; num: modelData.n; to: modelData.b } }
}
