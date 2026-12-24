// Ein Paket: App-Symbol (bzw. Kachel mit Initial), Name, Beschreibung, Version · Quelle, rechts
// der Installieren-Knopf (Fortschritt, Haken, Öffnen und Drei-Punkte-Menü).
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
    readonly property bool working: pk.busy && pk.target === pkg.id && (pk.action === "install" || pk.action === "remove")
    // Desktop-Eintrag nur für installierte Pakete nachschlagen (dpkg-Dateiliste)
    readonly property string desktop: pkg.installed && showAction ? actions.desktopForPackage(pkg.name) : ""
    height: 68; radius: Theme.radiusLg
    color: hm.containsMouse ? Qt.rgba(1, 1, 1, 0.05) : "transparent"
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    MouseArea { id: hm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: row.notes ? Qt.LeftButton : Qt.NoButton
        cursorShape: row.notes ? Qt.PointingHandCursor : Qt.ArrowCursor; onClicked: row.toggled() }
    AppIcon {
        id: tile
        x: 12; anchors.verticalCenter: parent.verticalCenter
        width: 44; height: 44
        icon: row.pkg.installed ? (row.desktop !== "" ? actions.iconOf(row.desktop) : row.pkg.name) : row.pkg.name
        name: row.pkg.name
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
    InstallButton {
        id: act
        visible: row.showAction
        anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
        working: row.working
        installed: row.pkg.installed
        // PackageKit meldet 101 für „unbekannt“
        progress: pk.percentage < 0 || pk.percentage > 100 ? -1 : pk.percentage / 100
        stage: pk.action === "remove" ? "Wird entfernt" : "Wird installiert"
        busyElsewhere: pk.busy && !row.working
        canOpen: row.desktop !== ""
        onInstall: pk.install(row.pkg.id)
        onOpen: actions.launch(row.desktop)
        onMenu: anchor => win.openMenu(anchor, row.desktop, true, () => pk.remove(row.pkg.id))
    }
}
