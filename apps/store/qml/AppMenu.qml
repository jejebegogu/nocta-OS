// Drei-Punkte-Menü einer App im App-Center: Desktop-Verknüpfung, ans Dock anheften (nur für
// installierte Apps mit Desktop-Eintrag) und Deinstallieren (rot, mit Mülleimer). Deinstallieren
// fragt mit einem zweiten Klick nach, damit ein Verklicker nichts löscht.
import QtQuick
import QtQuick.Templates as T
import Nocta.Design

T.Popup {
    id: m
    property string desktop: ""         // Desktop-Eintrag; leer = Verknüpfung/Anheften ausgeblendet
    property bool removable: true
    property bool hasShortcut: false
    property bool pinned: false
    property bool confirming: false
    signal shortcut()
    signal pin()
    signal uninstall()

    // unter dem Anker, rechtsbündig; ist unten im Fenster kein Platz, darüber
    function openAt(anchor) {
        parent = anchor
        x = anchor.width - width
        const below = anchor.mapToItem(null, 0, anchor.height + 6).y + implicitHeight <= anchor.Window.height
        y = below ? anchor.height + 6 : -implicitHeight - 6
        transformOrigin = below ? Item.TopRight : Item.BottomRight
        confirming = false
        open()
    }

    width: 284
    // Templates-Popup rechnet die Höhe nicht selbst aus
    implicitHeight: contentItem.implicitHeight + topPadding + bottomPadding
    padding: 6
    modal: false
    focus: true
    closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
    transformOrigin: Item.TopRight
    enter: Transition {
        ParallelAnimation {
            NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
            NumberAnimation { property: "scale"; from: 0.9; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        }
    }
    exit: Transition {
        ParallelAnimation {
            NumberAnimation { property: "opacity"; to: 0; duration: Theme.durationClose; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
            NumberAnimation { property: "scale"; to: 0.96; duration: Theme.durationClose; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
        }
    }
    background: Rectangle {
        radius: Theme.radiusLg
        color: Theme.colorSurfaceSunken
        border.width: 1; border.color: Theme.colorEdgeLight
        Rectangle { // weicher Schatten (schwebende Fläche)
            z: -1; anchors.fill: parent; anchors.topMargin: 6; anchors.margins: -3
            radius: parent.radius + 3; color: Theme.colorBelly
        }
    }

    component Entry: Rectangle {
        id: e
        property string glyph
        property string text
        property bool danger: false
        property bool done: false
        signal activated()
        width: parent ? parent.width : 0; height: 36; radius: Theme.radiusMd
        color: em.containsMouse ? (danger ? Qt.rgba(1, 0.6, 0.5, 0.16) : Theme.colorStateHover) : "transparent"
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        NGlyph {
            id: g; x: 10; anchors.verticalCenter: parent.verticalCenter; width: 18; height: 18
            name: e.done ? "check" : e.glyph
            color: e.danger ? Theme.colorDanger : (e.done ? Theme.colorAccent : (em.containsMouse ? Theme.colorTextPrimary : Theme.colorTextSecondary))
            scale: em.pressed ? 0.85 : 1
            Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        }
        Text {
            anchors.left: g.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter
            text: e.text; elide: Text.ElideRight
            color: e.danger ? Theme.colorDanger : (e.done ? Theme.colorTextSecondary : Theme.colorTextPrimary)
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: e.danger ? Font.DemiBold : Font.Medium
        }
        Accessible.role: Accessible.MenuItem; Accessible.name: e.text
        MouseArea { id: em; anchors.fill: parent; hoverEnabled: true; enabled: !e.done; cursorShape: Qt.PointingHandCursor; onClicked: e.activated() }
    }

    contentItem: Column {
        spacing: 2
        Entry {
            visible: m.desktop !== ""
            glyph: "desktop"; done: m.hasShortcut
            text: m.hasShortcut ? qsTr("Verknüpfung liegt auf dem Desktop") : qsTr("Desktop-Verknüpfung erstellen")
            onActivated: { m.shortcut(); m.close() }
        }
        Entry {
            visible: m.desktop !== ""
            glyph: "pin"; done: m.pinned
            text: m.pinned ? qsTr("Im Dock angeheftet") : qsTr("An Dock anheften")
            onActivated: { m.pin(); m.close() }
        }
        Rectangle { visible: m.desktop !== "" && m.removable; width: parent.width; height: 1; color: Theme.colorDivider }
        Entry {
            visible: m.removable
            glyph: "trash"; danger: true
            text: m.confirming ? qsTr("Wirklich deinstallieren?") : qsTr("Deinstallieren")
            onActivated: if (m.confirming) { m.uninstall(); m.close() } else m.confirming = true
        }
    }
}
