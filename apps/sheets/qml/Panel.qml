// Schwebende Karte mit Überschrift; sec ist das Ziel im Inhaltsverzeichnis
import QtQuick
import Nocta.Design
import Nocta.Sheets
Item {
    id: p
    property string title
    property string sec
    property alias tools: tools.data
    default property alias body: col.data
    property alias spacing: col.spacing
    property string node: "" // Überschrift, die selbst ein Knoten ist (Slots per level)
    property bool drop: false
    implicitHeight: col.y + col.implicitHeight + 13
    HoverHandler { id: h }
    transform: Translate { y: h.hovered ? -2 : 0; Behavior on y { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.OutCubic } } }
    onSecChanged: if (Doc.page && sec) Doc.page.sections[sec] = p
    Component.onCompleted: if (sec) reg()
    function reg() { let q = parent; while (q && !q.isSheet) q = q.parent; if (q) q.sections[sec] = p }
    Glass {}
    Rectangle { visible: p.drop; anchors { fill: parent; margins: -4 } radius: 21; color: Qt.alpha(Theme.colorAccent, 0.18); border { width: 2; color: Theme.colorAccent } }
    Item {
        id: head
        visible: p.title !== ""
        x: 13; y: 13; width: p.width - 26; height: visible ? 24 : 0
        Txt {
            id: ti
            text: p.title.toUpperCase(); font { pixelSize: 12; weight: Font.DemiBold; letterSpacing: 0.7 } fontSizeMode: Text.HorizontalFit; minimumPixelSize: 9; color: Theme.colorAccent
            width: Math.min(implicitWidth, parent.width - tools.width - 8); height: parent.height; elide: Text.ElideRight
            HoverHandler { id: th; enabled: p.node !== "" }
            Loader { active: p.node !== ""; anchors.fill: parent; sourceComponent: Node { node: p.node; near: th.hovered; outside: true } }
        }
        Row { id: tools; anchors { right: parent.right; verticalCenter: parent.verticalCenter } spacing: 4 }
    }
    Column { id: col; x: 13; y: head.visible ? 45 : 13; width: p.width - 26; spacing: 8 }
}
