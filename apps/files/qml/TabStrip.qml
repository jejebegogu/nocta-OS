// Tabs über der Werkzeugleiste (D-226), erst ab dem zweiten sichtbar. Klick wählt, × oder Mittelklick
// schließt, Ziehen sortiert um. Dateien darüber halten wechselt den Tab, loslassen legt in seinen Ordner ab.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

Item {
    id: strip
    required property ListModel tabs     // {tid, dir}
    required property int current
    property Component drop: null        // Ablageziel je Karte, bekommt dest und wechselt mit spring()
    signal picked(int index)
    signal closed(int index)
    signal added()
    signal moved(int from, int to)
    readonly property real cardW: Math.max(40, Math.min(200, (width - 2 * Theme.spacingMd - 34) / Math.max(1, tabs.count) - 4))
    Layout.fillWidth: true; Layout.preferredHeight: tabs.count > 1 ? 40 : 0
    Behavior on Layout.preferredHeight { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    visible: Layout.preferredHeight > 0; clip: true
    Accessible.role: Accessible.PageTabList; Accessible.name: qsTr("Tabs")
    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.colorDivider }
    Repeater {
        model: strip.tabs
        delegate: Rectangle {
            id: card
            required property int index
            required property string dir
            readonly property bool on: index === strip.current
            readonly property bool roomy: width >= 76
            property bool held: false
            property real heldX: 0
            x: held ? heldX : Theme.spacingMd + index * (strip.cardW + 4)
            Behavior on x { enabled: !card.held; NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            Behavior on width { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            z: held ? 1 : 0
            y: 6; width: strip.cardW; height: 28; radius: 14
            color: on ? Qt.rgba(1, 1, 1, 0.12) : m.containsMouse || xm.containsMouse ? Theme.colorStateHover : "transparent"
            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            border.width: on ? 1 : 0; border.color: Theme.colorEdgeLightSoft
            NGlyph { id: g; visible: card.roomy; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 14; height: 14; name: "folder"; color: card.on ? Theme.colorAccent : Theme.colorTextTertiary }
            Text {
                anchors { left: parent.left; leftMargin: card.roomy ? 30 : 10; right: parent.right; rightMargin: card.roomy ? 28 : 10; verticalCenter: parent.verticalCenter }
                text: fs.nameOf(card.dir); textFormat: Text.PlainText; elide: Text.ElideRight
                color: card.on ? Theme.colorTextPrimary : Theme.colorTextSecondary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: card.on ? Font.DemiBold : Font.Medium
            }
            MouseArea {
                id: m; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.LeftButton | Qt.MiddleButton
                property real grip: 0
                onPressed: (e) => { grip = e.x; if (e.button === Qt.LeftButton) strip.picked(card.index) }
                onPositionChanged: (e) => {
                    if (!(pressedButtons & Qt.LeftButton) || strip.tabs.count < 2 || (!card.held && Math.abs(e.x - grip) < Qt.styleHints.startDragDistance)) return
                    const at = mapToItem(strip, e.x, 0).x - grip, last = strip.tabs.count - 1
                    card.heldX = Math.max(Theme.spacingMd, Math.min(at, Theme.spacingMd + last * (strip.cardW + 4)))
                    card.held = true
                    const to = Math.max(0, Math.min(last, Math.round((card.heldX - Theme.spacingMd) / (strip.cardW + 4))))
                    if (to !== card.index) strip.moved(card.index, to)
                }
                onReleased: card.held = false
                onCanceled: card.held = false
                onClicked: (e) => { if (e.button === Qt.MiddleButton) strip.closed(card.index) }
                Accessible.role: Accessible.PageTab; Accessible.name: fs.nameOf(card.dir)
            }
            Loader {
                anchors.fill: parent; sourceComponent: strip.drop
                onLoaded: { item.dest = Qt.binding(() => card.dir); item.spring = () => strip.picked(card.index) }
            }
            Rectangle {
                visible: card.roomy && (card.on || m.containsMouse || xm.containsMouse)
                anchors { right: parent.right; rightMargin: 5; verticalCenter: parent.verticalCenter }
                width: 18; height: 18; radius: 9; color: xm.containsMouse ? Qt.rgba(1, 1, 1, 0.16) : "transparent"
                Text { anchors.centerIn: parent; text: "×"; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: 14 }
                MouseArea { id: xm; anchors.fill: parent; hoverEnabled: true; onClicked: strip.closed(card.index)
                    Accessible.role: Accessible.Button; Accessible.name: qsTr("Tab schließen") }
            }
        }
    }
    Rectangle {
        x: Theme.spacingMd + strip.tabs.count * (strip.cardW + 4); y: 6; width: 28; height: 28; radius: 14
        Behavior on x { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        color: am.containsMouse ? Theme.colorStateHover : "transparent"
        NGlyph { anchors.centerIn: parent; width: 14; height: 14; name: "plus"; color: Theme.colorTextSecondary }
        MouseArea { id: am; anchors.fill: parent; hoverEnabled: true; onClicked: strip.added()
            Accessible.role: Accessible.Button; Accessible.name: qsTr("Neuer Tab") }
    }
}
