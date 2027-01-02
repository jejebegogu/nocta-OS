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
    signal update()                 // nur diese App aktualisieren
    readonly property bool working: pk.busy && pk.target === pkg.id && (pk.action === "install" || pk.action === "remove")
    // Desktop-Eintrag nur für installierte Pakete nachschlagen (dpkg-Dateiliste)
    readonly property string desktop: pkg.installed && showAction ? actions.desktopForPackage(pkg.name) : ""
    // Name, Beschreibung und Symbol aus AppStream (DEP-11), sonst die Paketdaten
    // (Metapaket libreoffice hat keinen eigenen Eintrag: Symbol von Writer, Name und Text hier)
    readonly property var meta: {
        if (appstream.revision < 0) return {};
        if (pkg.name === "nocta-notes") return { name: "Penumbra", icon: "nocta-notes" };
        const m = appstream.info(pkg.name);
        if (!m.name && pkg.name === "libreoffice")
            return { name: "LibreOffice", summary: qsTr("Büropaket: Texte, Tabellen, Präsentationen und mehr"), icon: appstream.info("libreoffice-writer").icon || "libreoffice-startcenter" };
        return m;
    }
    readonly property string title: meta.name || pkg.name
    readonly property string technical: pkg.version + " · " + pkg.repo.replace(/^(manual|auto|installed):/, "")
    height: 68; radius: Theme.radiusLg
    color: hm.containsMouse ? Qt.rgba(1, 1, 1, 0.05) : "transparent"
    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
    Accessible.description: row.technical
    MouseArea { id: hm; anchors.fill: parent; hoverEnabled: true; acceptedButtons: row.notes ? Qt.LeftButton : Qt.NoButton
        cursorShape: row.notes ? Qt.PointingHandCursor : Qt.ArrowCursor; onClicked: row.toggled() }
    AppIcon {
        id: tile
        x: 12; anchors.verticalCenter: parent.verticalCenter
        width: 44; height: 44
        icon: row.pkg.installed && row.desktop !== "" ? actions.iconOf(row.desktop) : (row.meta.icon || row.pkg.name)
        name: row.title
    }
    Column {
        anchors.left: tile.right; anchors.leftMargin: 14; anchors.right: single.visible ? single.left : act.left; anchors.rightMargin: 14
        anchors.verticalCenter: parent.verticalCenter; spacing: 2
        Row {
            spacing: 8
            Text { text: row.title; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold }
            Rectangle {
                visible: row.pkg.info === "security"; anchors.verticalCenter: parent.verticalCenter
                width: secT.implicitWidth + 12; height: 18; radius: 9; color: Qt.rgba(1, 0.6, 0.5, 0.18)
                Text { id: secT; anchors.centerIn: parent; text: qsTr("Sicherheit"); color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold }
            }
        }
        Text { width: parent.width; text: row.meta.summary || row.pkg.summary || qsTr("Keine Beschreibung"); elide: Text.ElideRight; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
        // Version und Quelle nur bei Updates; beim Stöbern als Tooltip-Text für Neugierige
        Text { visible: !row.showAction; width: parent.width; text: row.technical + (row.detail ? " · " + row.detail : "") + (row.notes ? (row.expanded ? qsTr("  ▴ Änderungen") : qsTr("  ▾ Änderungen")) : ""); elide: Text.ElideRight; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
    }
    Rectangle { // Apps lassen sich einzeln aktualisieren, Bibliotheken nur mit allem anderen
        id: single
        readonly property bool here: pk.busy && pk.action === "update" && pk.target === row.pkg.id
        visible: !row.showAction && row.meta.name !== undefined
        anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
        width: singleText.implicitWidth + 32; height: 34; radius: 17
        opacity: (pk.busy || pk.snapshotBusy) && !here ? 0.4 : 1
        color: singleMouse.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06); border.width: 1; border.color: Theme.colorBorder
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Accessible.role: Accessible.Button
        Accessible.name: qsTr("Nur %1 aktualisieren").arg(row.title)
        Text { id: singleText; anchors.centerIn: parent; text: single.here ? (pk.percentage >= 0 && pk.percentage <= 100 ? pk.percentage + " %" : "…") : qsTr("Aktualisieren"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
        MouseArea { id: singleMouse; anchors.fill: parent; hoverEnabled: true; enabled: !pk.busy && !pk.snapshotBusy; onClicked: row.update() }
    }
    InstallButton {
        id: act
        visible: row.showAction
        anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
        working: row.working
        installed: row.pkg.installed
        // PackageKit meldet 101 für „unbekannt“
        progress: pk.percentage < 0 || pk.percentage > 100 ? -1 : pk.percentage / 100
        stage: pk.action === "remove" ? qsTr("Wird entfernt") : qsTr("Wird installiert")
        busyElsewhere: pk.busy && !row.working
        canOpen: row.desktop !== ""
        onInstall: pk.install(row.pkg.id)
        onOpen: actions.launch(row.desktop)
        onMenu: anchor => win.openMenu(anchor, row.desktop, true, () => pk.remove(row.pkg.id))
    }
}
