// Windows-Apps und Flathub-Apps: Suche im offiziellen WinGet-Katalog, Details und stille Installation über
// nocta-winget (nocta-pe, ohne Wine). Alles, was hier steht, kommt aus dem echten Katalog.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

Item {
    id: page
    // Quelle: winget (Windows-Apps) oder flathub (D-044); beide mit gleicher Schnittstelle
    property var src: winget
    property string unavailableTitle: qsTr("Windows-Apps sind nicht verfügbar")
    property string unavailableText: qsTr("nocta-winget wurde nicht gefunden. Ohne es lassen sich keine Windows-Programme suchen oder installieren.")
    property string searchName: qsTr("Windows-Programme suchen")
    property string searchHint: qsTr("Windows-Programme suchen – z. B. notepad, 7zip, inno")
    property string searching: qsTr("Suche im WinGet-Katalog …")
    property string intro: qsTr("Windows-Programme aus dem offiziellen WinGet-Katalog – laufen ohne Wine")
    // Geprüfte Programme (D-189): kurze Liste ohne Katalog, sofort da, Suche filtert beim Tippen
    property bool curated: false
    property string query: ""
    property string selected: ""
    readonly property var palette: ["#5EE8D2", "#C4644D", "#B8963A", "#8CCBF2", "#E07A93", "#2A9D8F"]
    function hash(s) { let h = 0; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0; return h }
    function desktopOf(id) { return src === flathub ? actions.desktopForFlatpak(id) : (src.desktops[id] || "") }
    readonly property var shown: {
        const all = page.src.results || []
        const q = page.curated ? page.query.toLowerCase() : ""
        return q === "" ? all : all.filter(x => (x.name + " " + x.publisher + " " + x.summary).toLowerCase().indexOf(q) >= 0)
    }
    function mb(b) { return b >= 1048576 ? (b / 1048576).toFixed(1).replace(".", Qt.locale().decimalPoint) + " MB" : Math.max(1, Math.round(b / 1024)) + qsTr(" kB") }
    readonly property var stageText: ({ download: qsTr("Wird geladen"), verify: qsTr("Wird geprüft"), install: qsTr("Wird installiert"), remove: qsTr("Wird entfernt"), done: qsTr("Fertig") })

    onCuratedChanged: if (curated && src.available) src.search("")
    Component.onCompleted: if (curated && src.available && !src.busy) src.search("")

    Connections {
        target: page.src
        function onFinished(action, ok) {
            if ((action === "install" || action === "remove") && ok) page.src.show(page.selected)
        }
    }

    // Ohne nocta-winget
    Column {
        visible: !page.src.available; anchors.centerIn: parent; spacing: 8; width: 440
        Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: page.unavailableTitle; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
        Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.Wrap; text: page.unavailableText; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
    }

    RowLayout {
        visible: page.src.available
        anchors.fill: parent; anchors.margins: Theme.spacingXl; spacing: Theme.spacingLg

        ColumnLayout {
            Layout.fillWidth: true; Layout.fillHeight: true; spacing: Theme.spacingLg
            Rectangle { // Suchpille
                Layout.fillWidth: true; Layout.preferredHeight: 44; radius: 22
                color: Theme.colorSurfaceSunken; opacity: 0.92
                border.width: ws.activeFocus ? 1.5 : 1; border.color: ws.activeFocus ? Theme.colorFocusRing : Theme.colorBorder
                NGlyph { id: wg; x: 16; anchors.verticalCenter: parent.verticalCenter; width: 18; height: 18; name: "search"; color: Theme.colorTextTertiary }
                TextInput {
                    id: ws
                    anchors.left: wg.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 16; anchors.verticalCenter: parent.verticalCenter
                    color: Theme.colorTextPrimary; clip: true; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg
                    Accessible.name: page.searchName
                    onTextChanged: if (page.curated) page.query = text.trim()
                    onAccepted: if (!page.curated && text.trim() && !page.src.busy) { page.query = text.trim(); page.src.search(page.query) }
                    Text { visible: !parent.text; text: page.searchHint; color: Theme.colorTextTertiary; font: parent.font }
                }
            }
            Text {
                Layout.fillWidth: true; wrapMode: Text.Wrap // sonst schöbe der Satz die Details aus dem Fenster
                text: page.src.busy && page.src.action === "search" ? page.searching
                    : page.query ? (page.shown.length + qsTr(" Treffer für „") + page.query + qsTr("“"))
                    : page.intro
                color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold; font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
            }
            ListView {
                Layout.fillWidth: true; Layout.fillHeight: true; clip: true; spacing: 4
                model: page.shown
                // Symbole für Treffer ohne eigenes Bild im Hintergrund holen (Windows-Katalog)
                onModelChanged: {
                    const r = page.shown
                    siteIcons.want(r.filter(x => !x.icon && x.icon_url).map(x => x.icon_url), "url")
                    siteIcons.want(r.filter(x => !x.icon && !x.icon_url && x.homepage).map(x => x.homepage), "site")
                }
                delegate: Rectangle {
                    id: r
                    required property var modelData
                    readonly property bool sel: page.selected === modelData.id
                    readonly property bool hov: rm.containsMouse
                    width: ListView.view.width; height: 72; radius: Theme.radiusLg
                    color: sel ? Theme.colorStateSelected : "transparent"
                    border.width: sel ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                    Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    // Schweben mit Schatten und Füllung von links unten (DESIGN.md)
                    transform: Translate {
                        x: r.hov ? 3 : 0; y: r.hov ? -2 : 0
                        Behavior on x { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Behavior on y { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    }
                    Repeater {
                        model: 3
                        Rectangle {
                            required property int index
                            z: -1; x: -(index + 1) - 1; width: r.width + 2 * (index + 1)
                            y: 3 + index; height: r.height + index; radius: r.radius + index
                            color: Theme.colorBelly; opacity: (r.hov ? 1 : (r.sel ? 0.6 : 0)) * [0.5, 0.28, 0.14][index]
                            Behavior on opacity { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        }
                    }
                    Rectangle {
                        anchors.fill: parent; radius: parent.radius; color: Theme.colorSheen
                        transformOrigin: Item.BottomLeft
                        scale: r.hov && !r.sel ? 1 : 0; opacity: r.hov && !r.sel ? 0.7 : 0
                        Behavior on scale { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Behavior on opacity { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    }
                    // Echtes Symbol (Flathub: lokale AppStream-Daten), sonst Kachel mit Anfangsbuchstaben
                    AppIcon {
                        id: tile; x: 12; anchors.verticalCenter: parent.verticalCenter; width: 42; height: 42
                        // Flathub: Pfad aus nocta-flatpak; Windows: Symbol der Herstellerseite (siteIcons)
                        icon: r.modelData.icon || siteIcons.icons[r.modelData.icon_url || ""] || siteIcons.icons[r.modelData.homepage || ""] || ""
                        name: r.modelData.name || r.modelData.id
                    }
                    Column {
                        anchors.left: tile.right; anchors.leftMargin: 14; anchors.right: rowBtn.left; anchors.rightMargin: 14; anchors.verticalCenter: parent.verticalCenter; spacing: 2
                        Text { width: parent.width; elide: Text.ElideRight; text: r.modelData.name || r.modelData.id; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold }
                        // Kurzbeschreibung; Windows-Katalog liefert in der Suche (noch) keine, dann der Herausgeber
                        Text { width: parent.width; elide: Text.ElideRight; text: r.modelData.summary || r.modelData.publisher || ""; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                        Text { visible: !!r.modelData.summary && r.modelData.publisher !== "Flathub"; width: parent.width; elide: Text.ElideRight; text: r.modelData.publisher || ""; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                    }
                    MouseArea { id: rm; anchors.fill: parent; hoverEnabled: true; enabled: !page.src.busy
                        onClicked: { page.selected = r.modelData.id; page.src.show(r.modelData.id) } }
                    // Installieren direkt in der Zeile (Details gibt es weiterhin per Klick auf die Zeile)
                    InstallButton {
                        id: rowBtn
                        readonly property bool installing: page.src.busy && (page.src.action === "install" || page.src.action === "remove") && page.src.target === r.modelData.id
                        readonly property bool done: page.src.installed.indexOf(r.modelData.id) >= 0
                        readonly property string desktop: !done ? "" : (page.src.target === r.modelData.id && page.src.desktop !== "" ? page.src.desktop
                            : page.desktopOf(r.modelData.id))
                        anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                        working: installing
                        installed: done
                        progress: installing ? page.src.progress : -1
                        stage: page.stageText[page.src.stage] || ""
                        busyElsewhere: page.src.busy && !installing
                        canOpen: desktop !== ""
                        hasMenu: desktop !== "" || page.src.canRemove
                        onInstall: { page.selected = r.modelData.id; page.src.install(r.modelData.id) }
                        onOpen: actions.launch(desktop)
                        onMenu: anchor => win.openMenu(anchor, desktop, page.src.canRemove, () => page.src.remove(r.modelData.id))
                    }
                }
            }
        }

        // Details
        Rectangle {
            id: card
            visible: page.selected !== ""
            Layout.preferredWidth: 320; Layout.fillHeight: true
            radius: Theme.radiusXl; color: Theme.colorSurfaceRaised; border.width: 1; border.color: Theme.colorEdgeLight
            readonly property var d: page.src.detail && page.src.detail.id === page.selected ? page.src.detail : ({})
            readonly property bool loading: page.src.busy && page.src.action === "show"
            readonly property bool installing: page.src.busy && (page.src.action === "install" || page.src.action === "remove") && page.src.target === page.selected
            readonly property bool done: page.src.installed.indexOf(page.selected) >= 0
            // Desktop-Eintrag: von der letzten Installation, sonst aus der Quelle
            readonly property string desktop: !done ? "" : (page.src.target === page.selected && page.src.desktop !== "" ? page.src.desktop
                : page.desktopOf(page.selected))
            // nocta-winget meldet installable=false samt Grund (z. B. MSI, nur ARM64)
            readonly property bool blocked: card.d.installable === false
            ColumnLayout {
                anchors.fill: parent; anchors.margins: Theme.spacingLg; spacing: Theme.spacingMd
                Text { Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d.name || page.selected; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold }
                Text { Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.loading ? qsTr("Details werden geladen …") : (card.d.publisher || "") + (card.d.version ? qsTr(" · Version ") + card.d.version : ""); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                Text { Layout.fillWidth: true; Layout.fillHeight: !card.d.tested; wrapMode: Text.Wrap; elide: Text.ElideRight; text: card.d.description || ""; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; lineHeight: 1.3 }
                Text { // Was in Nocta ausprobiert wurde
                    visible: !!card.d.tested
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: qsTr("Geprüft am %1 mit Version %2").arg(Qt.formatDate(new Date(card.d.tested_on + "T12:00:00"), Qt.locale().dateFormat(Locale.ShortFormat))).arg(card.d.version || "") + "\n" + (card.d.tested || "")
                    color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; lineHeight: 1.25
                }
                Text {
                    visible: !!card.d.limits
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: card.d.limits || ""
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                }
                Item { visible: !!card.d.tested; Layout.fillHeight: true }
                Repeater {
                    model: [
                        { k: qsTr("Lizenz"), v: card.d.license || "" },
                        { k: qsTr("Installer"), v: card.d.installer_type || "" },
                        { k: qsTr("Größe"), v: card.d.size ? page.mb(card.d.size) : "" },
                        { k: qsTr("Webseite"), v: card.d.homepage || "" }
                    ]
                    delegate: RowLayout {
                        required property var modelData
                        visible: modelData.v !== ""
                        Layout.fillWidth: true
                        Text { text: modelData.k; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; Layout.preferredWidth: 80 }
                        Text { Layout.fillWidth: true; elide: Text.ElideRight; text: modelData.v; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1 }
                    }
                }
                // Installieren → Fortschritt → Haken → Öffnen und Drei-Punkte-Menü (InstallButton)
                InstallButton {
                    id: ib
                    Layout.alignment: Qt.AlignRight
                    working: card.installing
                    installed: card.done
                    progress: card.installing ? page.src.progress : -1
                    stage: page.stageText[page.src.stage] || ""
                    busyElsewhere: page.src.busy && !card.installing || card.loading
                    installLabel: card.blocked ? qsTr("Nicht installierbar") : qsTr("Installieren")
                    enabled: !card.blocked
                    opacity: card.blocked ? 0.5 : 1
                    canOpen: card.desktop !== ""
                    hasMenu: card.desktop !== "" || page.src.canRemove
                    onInstall: page.src.install(page.selected)
                    onOpen: actions.launch(card.desktop)
                    onMenu: anchor => win.openMenu(anchor, card.desktop, page.src.canRemove, () => page.src.remove(page.selected))
                }
                Text {
                    visible: card.blocked && !!card.d.reason
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: card.d.reason || ""; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                }
                Text {
                    visible: page.src.error !== "" && page.src.target === page.selected
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: page.src.error; color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                }
            }
        }
    }
}
