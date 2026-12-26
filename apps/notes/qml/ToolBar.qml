// Werkzeuge in der Reihenfolge des Nutzers, waagrecht oder senkrecht. Die Markierung gleitet und
// dehnt sich zum neuen Werkzeug.
import QtQuick
import Nocta.Design

Item {
    id: t
    property var app
    property var canvas
    property bool upright: false
    readonly property var list: app.cfg.bar.order.filter(x => !app.cfg.bar.hidden.includes(x))
    implicitWidth: upright ? 52 : 0
    implicitHeight: upright ? 0 : 48
    Flickable {
        anchors.fill: parent; clip: true; boundsBehavior: Flickable.StopAtBounds
        contentWidth: t.upright ? width : Math.max(width, t.list.length * 46 + 12)
        contentHeight: t.upright ? Math.max(height, t.list.length * 46 + 12) : height
        Item {
            id: strip
            width: t.upright ? 46 : t.list.length * 46; height: t.upright ? t.list.length * 46 : 46
            x: (parent.width - width) / 2; y: (parent.height - height) / 2
            Rectangle {
                readonly property int at: t.list.indexOf(t.canvas.erasing ? "eraser" : t.app.cfg.tool)
                property real lead: Math.max(0, at) * 46
                property real trail: Math.max(0, at) * 46
                visible: at >= 0
                Behavior on lead { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                Behavior on trail { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                readonly property real a: Math.min(lead, trail)
                readonly property real b: Math.max(lead, trail) + 46
                x: t.upright ? 2 : a + 2; y: t.upright ? a + 2 : 2
                width: t.upright ? 42 : b - a - 4; height: t.upright ? b - a - 4 : 42
                radius: Theme.radiusMd; color: Theme.colorStateSelected; border.width: 1; border.color: Theme.colorEdgeLight
            }
            Repeater {
                model: t.list
                delegate: IconButton {
                    required property var modelData
                    required property int index
                    readonly property bool ruler: modelData === "ruler" || modelData === "geo"
                    readonly property bool now: !ruler && (t.canvas.erasing ? modelData === "eraser" : t.app.cfg.tool === modelData)
                    x: t.upright ? 0 : index * 46; y: t.upright ? index * 46 : 0; width: 46; height: 46; iconSize: 26
                    icon: modelData === "lasso" && t.app.cfg.lasso.rect ? "lassorect" : modelData
                    checked: ruler && t.canvas.ruler === (modelData === "ruler" ? 1 : 2)
                    iconColor: now ? Theme.colorTextPrimary : checked ? Theme.colorAccent : Theme.colorTextSecondary
                    tint: t.app.isPen(modelData) ? t.app.cfg.pens[modelData].color : modelData === "note" ? Qt.alpha(t.app.cfg.note.fill, 0.75) : modelData === "laser" ? t.app.cfg.laser.color : "transparent"
                    tip: t.app.toolName(modelData)
                    onClicked: { if (ruler) { const k = modelData === "ruler" ? 1 : 2; t.canvas.ruler = t.canvas.ruler === k ? 0 : k } else t.app.choose(modelData) }
                }
            }
        }
    }
}
