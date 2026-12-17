// Ein Paket: Kachel mit Initial (Farbe aus dem Namen), Name, Beschreibung, Version · Quelle,
// rechts Installieren/Entfernen bzw. Fortschritt.
import QtQuick
import Nocta.Design

Rectangle {
    id: row
    property var pkg
    property bool showAction: true
    property string detail: ""      // z. B. Größe eines Updates
    property bool notes: false      // Änderungsnotiz vorhanden → aufklappbar
    property bool expanded: false
    signal toggled()
    readonly property bool working: pk.busy && pk.target === pkg.id
    readonly property var palette: ["#5EE8D2", "#C4644D", "#B8963A", "#8CCBF2", "#E07A93", "#2A9D8F"]
    function hash(s) { let h = 0; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0; return h }
    height: 68; radius: Theme.radiusLg
    color: hm.containsMouse ? Qt.rgba(1, 1, 1, 0.05) : "transparent"
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    MouseArea { id: hm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: row.notes ? Qt.LeftButton : Qt.NoButton
        cursorShape: row.notes ? Qt.PointingHandCursor : Qt.ArrowCursor; onClicked: row.toggled() }
    Rectangle {
        id: tile
        x: 12; anchors.verticalCenter: parent.verticalCenter
        width: 44; height: 44; radius: 11
        readonly property color c: row.palette[row.hash(row.pkg.name) % row.palette.length]
        gradient: Gradient {
            GradientStop { position: 0; color: Qt.lighter(tile.c, 1.15) }
            GradientStop { position: 1; color: Qt.darker(tile.c, 1.6) }
        }
        border.width: 1; border.color: Qt.rgba(1, 1, 1, 0.35)
        Text { anchors.centerIn: parent; text: row.pkg.name.charAt(0).toUpperCase(); color: "#F4FBFA"; font.family: Theme.fontFamily; font.pixelSize: 20; font.weight: Font.Bold }
    }
    Column {
        anchors.left: tile.right; anchors.leftMargin: 14; anchors.right: act.left; anchors.rightMargin: 14
        anchors.verticalCenter: parent.verticalCenter; spacing: 2
        Row {
            spacing: 8
            Text { text: row.pkg.name; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold }
            Rectangle {
                visible: row.pkg.info === "security"; anchors.verticalCenter: parent.verticalCenter
                width: secT.implicitWidth + 12; height: 18; radius: 9; color: Qt.rgba(1, 0.6, 0.5, 0.18)
                Text { id: secT; anchors.centerIn: parent; text: "Sicherheit"; color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold }
            }
        }
        Text { width: parent.width; text: row.pkg.summary || "Keine Beschreibung"; elide: Text.ElideRight; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
        Text { width: parent.width; text: row.pkg.version + " · " + row.pkg.repo.replace(/^(manual|auto|installed):/, "") + (row.detail ? " · " + row.detail : "") + (row.notes ? (row.expanded ? "  ▴ Änderungen" : "  ▾ Änderungen") : ""); elide: Text.ElideRight; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
    }
    Item {
        id: act
        visible: row.showAction
        anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
        width: 128; height: 32
        Rectangle { // Fortschritt
            visible: row.working; anchors.fill: parent; radius: 16; color: Theme.colorSurfaceSunken
            border.width: 1; border.color: Theme.colorBorder; clip: true
            Rectangle { height: parent.height; radius: 16; color: Theme.colorAccentSubtle; width: pk.percentage < 0 ? parent.width * 0.3 : parent.width * pk.percentage / 100
                SequentialAnimation on x { running: row.working && pk.percentage < 0; loops: Animation.Infinite
                    NumberAnimation { from: 0; to: 90; duration: 700; easing.type: Easing.InOutSine } NumberAnimation { from: 90; to: 0; duration: 700; easing.type: Easing.InOutSine } }
            }
            Text { anchors.centerIn: parent; text: pk.percentage < 0 ? "Bitte warten …" : pk.percentage + " %"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.DemiBold }
        }
        Rectangle {
            visible: !row.working
            readonly property bool inst: row.pkg.installed
            anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
            width: bt.implicitWidth + 32; height: 32; radius: 16
            opacity: pk.busy ? 0.4 : 1
            color: inst ? (bm.containsMouse ? Qt.rgba(1, 0.6, 0.5, 0.22) : Qt.rgba(1, 1, 1, 0.06)) : (bm.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
            border.width: inst ? 1 : 0; border.color: Theme.colorBorder
            Accessible.role: Accessible.Button; Accessible.name: (inst ? "Entfernen: " : "Installieren: ") + row.pkg.name
            Text { id: bt; anchors.centerIn: parent; text: parent.inst ? "Entfernen" : "Installieren"; color: parent.inst ? Theme.colorTextPrimary : Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
            MouseArea { id: bm; anchors.fill: parent; hoverEnabled: true; enabled: !pk.busy; onClicked: parent.inst ? pk.remove(row.pkg.id) : pk.install(row.pkg.id) }
        }
    }
}
