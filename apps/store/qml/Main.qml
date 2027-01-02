// App-Center: Entdecken (Suche, Empfehlungen, beliebte Apps), Updates über PackageKit,
// Windows-Apps und Flathub. Was angezeigt wird, kommt aus den echten Quellen; ohne PackageKit
// steht das ehrlich da.
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Nocta.Design

Window {
    id: win
    width: 1120; height: 700
    minimumWidth: 640; minimumHeight: 420
    visible: true
    title: qsTr("App-Center")
    color: "transparent"

    property int page: startPage
    property string lastQuery: ""
    property string notice: ""
    // Empfehlungen: echte Debian-Paketnamen, Daten kommen per Resolve aus den Quellen
    readonly property var recommended: ["firefox-esr", "thunderbird", "libreoffice", "gimp", "inkscape", "krita", "vlc", "obs-studio", "audacity", "kdenlive"]

    property bool onlyUpdate: false // zuletzt eine App allein aktualisiert
    Component.onCompleted: { if (pk.available) { pk.resolve(recommended) } }
    Connections {
        target: pk
        function onFinished(action, ok) {
            if (action === "resolve" && win.page === 1) pk.getUpdates()
            if (action === "install") win.finishedInstall(ok, pk.target.split(";")[0], ok ? actions.desktopForPackage(pk.target.split(";")[0]) : "")
            if (action === "remove") win.say(ok ? qsTr("Entfernt") : qsTr("Entfernen fehlgeschlagen"))
            if (action === "update") win.say(ok ? (win.onlyUpdate ? qsTr("Update installiert") : qsTr("Alle Updates installiert")) : qsTr("Aktualisierung fehlgeschlagen"))
        }
    }
    function say(t) { notice = t; noticeTimer.restart() }
    // Nach einer Installation: Mitteilung ans System (auch wenn das Fenster im Hintergrund ist)
    function finishedInstall(ok, name, desktop) {
        const shown = desktop ? actions.nameOf(desktop) : name
        if (ok) actions.notify(shown + qsTr(" ist installiert"), desktop ? qsTr("Bereit zum Öffnen – im Starter oder hier im App-Center.") : qsTr("Installation abgeschlossen."), desktop ? actions.iconOf(desktop) : "nocta-store")
        else win.say(qsTr("Installation von ") + shown + qsTr(" fehlgeschlagen"))
    }
    Connections {
        target: appinst
        function onFinished(action, ok) {
            const e = popular.apps.find(a => a.id === appinst.target)
            const n = e ? e.name : appinst.target
            if (action === "install") win.finishedInstall(ok, n, appinst.desktop)
            if (action === "remove") win.say(ok ? n + qsTr(" entfernt") : qsTr("Entfernen fehlgeschlagen: ") + appinst.error)
            popular.refresh()
        }
    }
    Connections {
        target: flathub
        function onFinished(action, ok) {
            if (action === "install") win.finishedInstall(ok, flathub.detail.name || flathub.target, ok ? (flathub.desktop || actions.desktopForFlatpak(flathub.target)) : "")
            if (action === "remove") win.say(ok ? qsTr("Entfernt") : qsTr("Entfernen fehlgeschlagen: ") + flathub.error)
        }
    }
    Connections {
        target: winget
        function onFinished(action, ok) { if (action === "install") win.finishedInstall(ok, winget.detail.name || winget.target, ok ? winget.desktop : "") }
    }

    Connections {
        target: verified
        function onFinished(action, ok) {
            const e = verified.results.find(a => a.id === verified.target)
            const n = e ? e.name : verified.target
            if (action === "install") win.finishedInstall(ok, n, ok ? verified.desktop : "")
            if (action === "remove") win.say(ok ? n + qsTr(" entfernt") : qsTr("Entfernen fehlgeschlagen: ") + verified.error)
        }
    }

    // Drei-Punkte-Menü, geteilt von allen Listen
    property var menuUninstall: null
    function openMenu(anchor, desktop, removable, uninstall) {
        appMenu.desktop = desktop
        appMenu.removable = removable
        appMenu.hasShortcut = actions.hasShortcut(desktop)
        appMenu.pinned = actions.isPinned(desktop)
        win.menuUninstall = uninstall
        appMenu.openAt(anchor)
    }
    AppMenu {
        id: appMenu
        onShortcut: win.say(actions.createShortcut(desktop) !== "" ? qsTr("Verknüpfung liegt auf dem Desktop") : qsTr("Verknüpfung konnte nicht angelegt werden"))
        onPin: win.say(actions.pin(desktop) ? qsTr("Im Dock angeheftet") : qsTr("Anheften hat nicht geklappt (nocta-ctl fehlt?)"))
        onUninstall: if (win.menuUninstall) win.menuUninstall()
    }
    function mb(b) { return b >= 1048576 ? (b / 1048576).toFixed(1).replace(".", Qt.locale().decimalPoint) + " MB" : Math.max(1, Math.round(b / 1024)) + qsTr(" kB") }
    Timer { id: noticeTimer; interval: 4000; onTriggered: win.notice = "" }
    onActiveChanged: if (active) popular.refresh() // nach einer Installation im Terminal
    onPageChanged: if (page === 1 && !pk.busy) pk.getUpdates()

    Shortcut { sequence: "Ctrl+F"; onActivated: { win.page = 0; search.forceActiveFocus() } }
    Shortcut { sequence: "Ctrl+Q"; onActivated: Qt.quit() }

    RowLayout {
        anchors.fill: parent; spacing: 0
        Rectangle {
            Layout.fillHeight: true; Layout.preferredWidth: 212
            color: Qt.rgba(0, 0, 0, 0.14)
            Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.colorDivider }
            Column {
                anchors.fill: parent; anchors.margins: Theme.spacingMd; spacing: 2
                Text { text: qsTr("App-Center"); color: Theme.colorTextPrimary; leftPadding: Theme.spacingSm; topPadding: Theme.spacingXs; bottomPadding: Theme.spacingMd; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
                Repeater {
                    model: [ { n: qsTr("Entdecken"), g: "search" }, { n: qsTr("Updates"), g: "download" }, { n: qsTr("Windows-Apps"), g: "desktop" }, { n: qsTr("Flathub"), g: "globe" } ]
                    delegate: Rectangle {
                        required property var modelData
                        required property int index
                        readonly property bool sel: win.page === index
                        width: parent.width; height: 36; radius: Theme.radiusMd
                        color: sel ? Theme.colorStateSelected : (sm.containsMouse ? Theme.colorStateHover : "transparent")
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        border.width: sel ? 1 : 0; border.color: Theme.colorEdgeLightSoft
                        Rectangle {
                            id: chip; x: 8; anchors.verticalCenter: parent.verticalCenter; width: 24; height: 24; radius: Theme.radiusSm
                            color: sel ? Theme.colorAccent : Qt.rgba(1, 1, 1, 0.07)
                            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            NGlyph { anchors.centerIn: parent; width: 16; height: 16; name: modelData.g; color: sel ? Theme.colorTextOnAccent : Theme.colorTextSecondary }
                        }
                        Text { anchors.left: chip.right; anchors.leftMargin: 10; anchors.verticalCenter: parent.verticalCenter; text: modelData.n; color: sel ? Theme.colorTextPrimary : Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: sel ? Font.DemiBold : Font.Medium }
                        Rectangle { // Anzahl Updates
                            visible: index === 1 && pk.updates.length > 0
                            anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter
                            width: Math.max(20, cnt.implicitWidth + 10); height: 20; radius: 10; color: Theme.colorAccent
                            Text { id: cnt; anchors.centerIn: parent; text: pk.updates.length; color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.Bold }
                        }
                        MouseArea { id: sm; anchors.fill: parent; hoverEnabled: true; onClicked: win.page = index }
                    }
                }
            }
        }

        Item {
            Layout.fillWidth: true; Layout.fillHeight: true

            // Ohne PackageKit
            Column {
                visible: !pk.available && win.page === 1; anchors.centerIn: parent; spacing: 8; width: 420
                Rectangle { // schwebende Glaskachel mit Symbol, damit der leere Zustand nicht flach wirkt
                    anchors.horizontalCenter: parent.horizontalCenter; width: 64; height: 64; radius: Theme.radiusLg
                    color: Theme.colorSurfaceRaised; border.width: 1; border.color: Theme.colorBorder
                    Rectangle { anchors.fill: parent; anchors.topMargin: 10; z: -1; radius: parent.radius; color: "#000000"; opacity: 0.22; scale: 0.92 }
                    NGlyph { anchors.centerIn: parent; width: 28; height: 28; name: "download"; color: Theme.colorTextTertiary }
                }
                Item { width: 1; height: 6 }
                Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: qsTr("PackageKit ist nicht erreichbar"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
                Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.Wrap; text: qsTr("Ohne den Paketdienst (packagekit, System-D-Bus) kann hier nichts gesucht oder installiert werden."); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
            }

            // Entdecken (beliebte Apps gehen auch ohne PackageKit)
            ColumnLayout {
                visible: win.page === 0
                anchors.fill: parent; anchors.margins: Theme.spacingXl; spacing: Theme.spacingLg
                Rectangle { // große Suchpille
                    visible: pk.available
                    Layout.fillWidth: true; Layout.preferredHeight: 44; radius: 22
                    color: Theme.colorSurfaceSunken; opacity: 0.92
                    border.width: search.activeFocus ? 1.5 : 1; border.color: search.activeFocus ? Theme.colorFocusRing : Theme.colorBorder
                    NGlyph { id: sg; x: 16; anchors.verticalCenter: parent.verticalCenter; width: 18; height: 18; name: "search"; color: Theme.colorTextTertiary }
                    TextInput {
                        id: search
                        anchors.left: sg.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 16; anchors.verticalCenter: parent.verticalCenter
                        color: Theme.colorTextPrimary; clip: true; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg
                        Accessible.name: qsTr("Apps suchen")
                        focus: true
                        onAccepted: if (text.trim() && !pk.busy) { win.lastQuery = text.trim(); pk.search(win.lastQuery) }
                        Keys.onEscapePressed: { text = ""; win.lastQuery = ""; pk.resolve(win.recommended) }
                        Text { visible: !parent.text; text: qsTr("Programme suchen – z. B. Bildbearbeitung, gimp, vlc"); color: Theme.colorTextTertiary; font: parent.font }
                    }
                }
                // Beliebt und Empfohlen scrollen gemeinsam (Nutzerwunsch 2026-12-24); nur die Suche
                // bleibt oben stehen
                ListView {
                    id: discoverList
                    property bool touched: false
                    onMovementStarted: touched = true
                    Layout.fillWidth: true; Layout.fillHeight: true
                    clip: true; spacing: 2
                    boundsBehavior: Flickable.StopAtBounds
                    // Ohne Suche: was unter „Beliebt“ steht, nicht noch einmal unter „Empfohlen“
                    readonly property var popularNames: {
                        const out = {};
                        for (const a of popular.apps) {
                            out[a.id.toLowerCase()] = true;
                            out[a.name.toLowerCase().replace(/ /g, "-")] = true;
                            out[a.name.toLowerCase().replace(/ /g, "")] = true;
                        }
                        return out;
                    }
                    readonly property var shown: {
                        const out = [];
                        for (let n = 0; n < pk.results.length; n++)
                            if (win.lastQuery || !popularNames[String(pk.results[n].name).toLowerCase()]) out.push(n);
                        return out;
                    }
                    header: Column {
                        width: discoverList.width; spacing: Theme.spacingLg; bottomPadding: Theme.spacingMd
                        // Wächst der Kopf (Daten kommen später), bleibt die Liste sonst mitten im Kopf stehen
                        onHeightChanged: if (!discoverList.touched) discoverList.positionViewAtBeginning()
                    // Beliebt (D-054): Apps mit eigener Installation aus der Quelle des Herstellers
                    Text {
                        visible: !win.lastQuery
                        text: qsTr("Beliebt")
                        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold; font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
                    }
                    Grid {
                        id: popularRow
                        visible: !win.lastQuery
                        width: parent.width; columns: 4; spacing: Theme.spacingMd
                        readonly property real cardWidth: (width - spacing * 3) / 4
                        Repeater {
                            // Anzahl statt Liste als Modell: Beim Aktualisieren bleiben die Karten erhalten
                            // (sonst bricht die Haken-Animation ab)
                            model: popular.apps.length
                            Rectangle {
                                id: card
                                required property int index
                                readonly property var modelData: popular.apps[index]
                                readonly property bool working: appinst.busy && appinst.target === modelData.id && (appinst.action === "install" || appinst.action === "remove")
                                readonly property bool inst: modelData.installed || appinst.installed.indexOf(modelData.id) >= 0
                                readonly property string desktop: modelData.desktop || (appinst.target === modelData.id && inst ? appinst.desktop : "")
                                width: popularRow.cardWidth; height: 124; radius: Theme.radiusLg
                                color: ch.hovered ? Theme.colorSurfaceRaised : Qt.rgba(1, 1, 1, 0.04)
                                border.width: 1; border.color: Theme.colorBorder
                                Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                                Accessible.role: Accessible.Button
                                Accessible.name: card.modelData.name
                                AppIcon {
                                    id: cic
                                    x: Theme.spacingMd; y: Theme.spacingMd; width: 36; height: 36
                                    icon: card.modelData.icon.startsWith("/") || card.desktop === "" ? card.modelData.icon : actions.iconOf(card.desktop)
                                    name: card.modelData.name
                                    // schwebt beim Darüberfahren leicht an
                                    scale: ch.hovered ? 1.06 : 1
                                    Behavior on scale { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                                }
                                Column {
                                    anchors.left: cic.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.top: parent.top; anchors.margins: Theme.spacingMd; spacing: 2
                                    Text { text: card.modelData.name; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold; elide: Text.ElideRight; width: parent.width }
                                    Text { text: card.modelData.summary; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight; width: parent.width }
                                }
                                HoverHandler { id: ch }
                                InstallButton {
                                    anchors.right: parent.right; anchors.bottom: parent.bottom; anchors.margins: Theme.spacingMd
                                    working: card.working
                                    installed: card.inst
                                    progress: card.working ? appinst.progress : -1
                                    stage: ({ download: qsTr("Wird geladen"), verify: qsTr("Wird geprüft"), install: qsTr("Wird installiert"), remove: qsTr("Wird entfernt"), done: qsTr("Fertig") })[appinst.stage] || ""
                                    busyElsewhere: appinst.busy && !card.working
                                    canOpen: card.desktop !== "" || card.modelData.installed
                                    hasMenu: card.desktop !== "" || card.modelData.removable
                                    onInstall: card.modelData.terminal ? (popular.open(card.modelData.id) || win.say(qsTr("Konnte das Terminal nicht starten (nocta-terminal fehlt?)")))
                                        : (appinst.install(card.modelData.id) || win.say(appinst.available ? qsTr("Gerade läuft schon eine Installation") : qsTr("nocta-app-install fehlt")))
                                    onOpen: if (!popular.open(card.modelData.id)) win.say(qsTr("Konnte %1 nicht starten").arg(card.modelData.name))
                                    onMenu: anchor => win.openMenu(anchor, card.desktop, card.modelData.removable, () => appinst.remove(card.modelData.id))
                                }
                            }
                        }
                    }
                    Text {
                        visible: !pk.available
                        width: parent.width; wrapMode: Text.Wrap
                        text: qsTr("PackageKit ist nicht erreichbar – Programme aus den Debian-Quellen lassen sich gerade nicht suchen oder installieren.")
                        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                    }
                    Text {
                        visible: pk.available
                        text: pk.busy && (pk.action === "search" || pk.action === "resolve") ? qsTr("Suche läuft …")
                            : win.lastQuery ? (pk.results.length + qsTr(" Treffer für „") + win.lastQuery + qsTr("“")) : qsTr("Empfohlen")
                        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold; font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
                    }
                    }
                    // Anzahl statt Liste: Nach einer Installation bleiben die Zeilen erhalten (Haken-Animation)
                    model: pk.available ? shown.length : 0
                    delegate: PkgRow { required property int index; pkg: pk.results[discoverList.shown[index]] || ({ id: "", name: "", version: "", repo: "", installed: false }); width: ListView.view.width }
                }
            }

            // Updates
            ColumnLayout {
                visible: pk.available && win.page === 1
                anchors.fill: parent; anchors.margins: Theme.spacingXl; spacing: Theme.spacingLg
                // Kopf scrollt mit der Liste mit
                ListView {
                    id: updList
                    property bool touched: false
                    onMovementStarted: touched = true
                    Layout.fillWidth: true; Layout.fillHeight: true; clip: true; spacing: 2
                    boundsBehavior: Flickable.StopAtBounds
                    header: Column {
                        width: updList.width; spacing: Theme.spacingLg; bottomPadding: Theme.spacingMd
                        // Wächst der Kopf (Daten kommen später), bleibt die Liste sonst mitten im Kopf stehen
                        onHeightChanged: if (!updList.touched) updList.positionViewAtBeginning()
                    RowLayout {
                        width: parent.width; spacing: Theme.spacingMd
                        Column {
                            Layout.fillWidth: true; spacing: 2
                            Text { text: pk.updates.length ? pk.updates.length + (pk.updates.length === 1 ? qsTr(" Update verfügbar") : qsTr(" Updates verfügbar")) : (pk.busy ? qsTr("Suche nach Updates …") : qsTr("Alles ist aktuell")); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold }
                            Text {
                                readonly property int sec: pk.updates.filter(u => u.info === "security").length
                                readonly property string size: pk.downloadSize > 0 ? qsTr(" · etwa ") + win.mb(pk.downloadSize) : ""
                                text: (sec ? sec + qsTr(" davon Sicherheitsupdates") : qsTr("Updates kommen aus den Debian-Paketquellen")) + size
                                color: sec ? Theme.colorDanger : Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                            }
                        }
                        Rectangle {
                            width: rt.implicitWidth + 32; height: 34; radius: 17; opacity: pk.busy ? 0.4 : 1
                            color: rm.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06); border.width: 1; border.color: Theme.colorBorder
                            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            Text { id: rt; anchors.centerIn: parent; text: qsTr("Erneut suchen"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                            MouseArea { id: rm; anchors.fill: parent; hoverEnabled: true; enabled: !pk.busy; onClicked: pk.refreshCache() }
                        }
                        Rectangle {
                            visible: pk.updates.length > 0
                            width: ut.implicitWidth + 32; height: 34; radius: 17; opacity: pk.busy ? 0.4 : 1
                            color: um.containsMouse ? Theme.colorAccentHover : Theme.colorAccent
                            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            Text { id: ut; anchors.centerIn: parent; text: qsTr("Alle aktualisieren"); color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                            MouseArea { id: um; anchors.fill: parent; hoverEnabled: true; enabled: !pk.busy && !pk.snapshotBusy; onClicked: { win.onlyUpdate = false; snapSw.checked ? pk.snapshotThenUpdate() : pk.updateAll() } }
                        }
                    }
                    RowLayout { // Wiederherstellungspunkt vor dem Aktualisieren
                        visible: pk.updates.length > 0
                        width: parent.width; spacing: Theme.spacingMd
                        Text {
                            Layout.fillWidth: true; wrapMode: Text.Wrap
                            text: pk.snapshotBusy ? qsTr("Wiederherstellungspunkt wird angelegt …")
                                : pk.snapshotNote !== "" ? pk.snapshotNote
                                : qsTr("Vorher einen Wiederherstellungspunkt anlegen. Geht etwas schief, setzt du das System unter Einstellungen → Wiederherstellung zurück.")
                            color: pk.snapshotWarning ? Theme.colorWarning : Theme.colorTextSecondary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                        NSwitch { id: snapSw; checked: true; enabled: !pk.busy && !pk.snapshotBusy }
                    }
                    Rectangle { // Fortschritt beim Aktualisieren/Suchen
                        visible: pk.busy && (pk.action === "update" || pk.action === "refresh")
                        width: parent.width; height: 6; radius: 3; color: Theme.colorSurfaceSunken
                        Rectangle { height: 6; radius: 3; color: Theme.colorAccent; width: parent.width * Math.max(0.04, pk.percentage / 100) }
                    }
                    Rectangle { // Neustart nötig (nach dem Aktualisieren)
                        visible: pk.restartNeeded && !pk.busy
                        width: parent.width; height: 56; radius: Theme.radiusLg
                        color: Theme.colorAccentSubtle; border.width: 1; border.color: Theme.colorEdgeLight
                        RowLayout {
                            anchors.fill: parent; anchors.leftMargin: Theme.spacingLg; anchors.rightMargin: Theme.spacingMd; spacing: Theme.spacingMd
                            Text { Layout.fillWidth: true; text: qsTr("Neustart erforderlich – erst danach sind alle Updates aktiv."); elide: Text.ElideRight; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                            Rectangle {
                                width: rbt.implicitWidth + 32; height: 34; radius: 17
                                color: rbm.containsMouse ? Theme.colorAccentHover : Theme.colorAccent
                                Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                                Text { id: rbt; anchors.centerIn: parent; text: qsTr("Jetzt neu starten"); color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                                MouseArea { id: rbm; anchors.fill: parent; hoverEnabled: true; onClicked: pk.reboot() }
                            }
                        }
                    }
                    }
                    model: pk.updates
                    delegate: Column {
                        id: ud
                        required property var modelData
                        readonly property var info: pk.updateInfo[modelData.id] || ({})
                        property bool open: false
                        width: ListView.view.width
                        readonly property bool loaded: ud.info.changelog !== undefined
                        PkgRow { pkg: ud.modelData; showAction: false; width: parent.width; detail: ud.info.size ? win.mb(ud.info.size) : ""
                            notes: true; expanded: ud.open
                            onUpdate: { win.onlyUpdate = true; pk.updateOne(ud.modelData.name) }
                            onToggled: { ud.open = !ud.open; if (ud.open && !ud.loaded && !pk.busy) pk.updateDetail(ud.modelData.id) } }
                        Text {
                            visible: ud.open && !ud.loaded
                            x: 70; bottomPadding: Theme.spacingMd
                            text: pk.busy && pk.target === ud.modelData.id ? qsTr("Änderungen werden geladen …") : qsTr("Änderungen konnten nicht geladen werden")
                            color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                        }
                        Text { // Änderungsnotiz aus den Paketquellen (debian/changelog)
                            visible: ud.open && ud.loaded
                            x: 70; width: parent.width - 90; bottomPadding: Theme.spacingMd
                            text: (ud.info.changelog || ud.info.text || qsTr("Keine Änderungsnotiz in den Paketquellen")).split("\n").slice(0, 14).join("\n")
                            wrapMode: Text.Wrap; color: Theme.colorTextSecondary; font.family: "JetBrains Mono"; font.pixelSize: Theme.fontSizeCaption + 1
                        }
                    }
                }
            }

            // Windows-Apps: geprüfte Programme direkt vom Hersteller (D-189), daneben der ganze WinGet-Katalog
            Item {
                id: winApps
                property int tab: 0
                visible: win.page === 2
                anchors.fill: parent
                Rectangle { // Umschalter
                    id: winTabs
                    visible: verified.available
                    x: Theme.spacingXl; y: Theme.spacingXl; z: 1
                    width: tabRow.width + 6; height: 36; radius: 18
                    color: Theme.colorSurfaceSunken; border.width: 1; border.color: Theme.colorBorder
                    Row {
                        id: tabRow
                        x: 3; y: 3
                        Repeater {
                            model: [qsTr("Geprüft in Nocta"), qsTr("WinGet-Katalog")]
                            Rectangle {
                                id: tabItem
                                required property string modelData
                                required property int index
                                readonly property bool sel: winApps.tab === index
                                width: tabText.implicitWidth + 32; height: 30; radius: 15
                                color: sel ? Theme.colorAccent : (tabMouse.containsMouse ? Theme.colorStateHover : "transparent")
                                Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                                Accessible.role: Accessible.PageTab
                                Accessible.name: modelData
                                Text { id: tabText; anchors.centerIn: parent; text: tabItem.modelData; color: tabItem.sel ? Theme.colorTextOnAccent : Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                                MouseArea { id: tabMouse; anchors.fill: parent; hoverEnabled: true; onClicked: winApps.tab = tabItem.index }
                            }
                        }
                    }
                }
                WinPage {
                    visible: winApps.tab === 0
                    anchors.fill: parent; anchors.topMargin: verified.available ? winTabs.height + Theme.spacingMd : 0
                    src: verified
                    curated: true
                    searchName: qsTr("Geprüfte Windows-Programme durchsuchen")
                    searchHint: qsTr("Geprüfte Programme durchsuchen")
                    searching: qsTr("Liste wird geladen …")
                    intro: qsTr("In Nocta benutzt und geprüft · Download direkt vom Hersteller")
                }
                WinPage {
                    visible: winApps.tab === 1
                    anchors.fill: parent; anchors.topMargin: verified.available ? winTabs.height + Theme.spacingMd : 0
                }
            }

            // Flathub-Apps (D-044): Discord, Spotify & Co. über nocta-flatpak ins eigene Konto
            WinPage {
                visible: win.page === 3
                anchors.fill: parent
                src: flathub
                unavailableTitle: qsTr("Flathub ist nicht verfügbar")
                unavailableText: qsTr("nocta-flatpak oder flatpak wurde nicht gefunden.")
                searchName: qsTr("Flathub-Apps suchen")
                searchHint: qsTr("Apps suchen – z. B. Discord, Spotify, OBS")
                searching: qsTr("Suche auf Flathub …")
                intro: qsTr("Apps von Flathub – laufen abgeschottet im eigenen Konto, Updates täglich automatisch")
            }

            // Meldungen
            Rectangle {
                visible: pk.error !== "" || win.notice !== ""
                anchors.horizontalCenter: parent.horizontalCenter; anchors.bottom: parent.bottom; anchors.bottomMargin: Theme.spacingLg
                width: Math.min(parent.width - 48, mt.implicitWidth + 36); height: 36; radius: 18
                color: "#E61E2B35"; border.width: 1; border.color: pk.error ? Qt.rgba(1, 0.6, 0.5, 0.5) : Theme.colorEdgeLight
                Text { id: mt; anchors.centerIn: parent; width: Math.min(implicitWidth, parent.width - 36); elide: Text.ElideRight; text: pk.error || win.notice; color: pk.error ? Theme.colorDanger : Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
            }
        }
    }
}
