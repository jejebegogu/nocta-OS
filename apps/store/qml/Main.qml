// Software: Entdecken (Suche, Empfehlungen) und Updates über PackageKit. Was angezeigt wird,
// kommt aus den echten Paketquellen; ohne PackageKit steht das ehrlich da.
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Nocta.Design

Window {
    id: win
    width: 960; height: 640
    minimumWidth: 640; minimumHeight: 420
    visible: true
    title: "Software"
    color: "transparent"

    property int page: startPage
    property string lastQuery: ""
    property string notice: ""
    // Empfehlungen: echte Debian-Paketnamen, Daten kommen per Resolve aus den Quellen
    readonly property var recommended: ["firefox-esr", "thunderbird", "libreoffice", "gimp", "inkscape", "krita", "vlc", "obs-studio", "audacity", "kdenlive"]

    Component.onCompleted: { if (pk.available) { pk.resolve(recommended) } }
    Connections {
        target: pk
        function onFinished(action, ok) {
            if (action === "resolve" && win.page === 1) pk.getUpdates()
            if (action === "install") win.say(ok ? "Installiert" : "Installation fehlgeschlagen")
            if (action === "remove") win.say(ok ? "Entfernt" : "Entfernen fehlgeschlagen")
            if (action === "update") win.say(ok ? "Alle Updates installiert" : "Aktualisierung fehlgeschlagen")
        }
    }
    function say(t) { notice = t; noticeTimer.restart() }
    Timer { id: noticeTimer; interval: 4000; onTriggered: win.notice = "" }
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
                Text { text: "Software"; color: Theme.colorTextPrimary; leftPadding: Theme.spacingSm; topPadding: Theme.spacingXs; bottomPadding: Theme.spacingMd; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
                Repeater {
                    model: [ { n: "Entdecken", g: "search" }, { n: "Updates", g: "download" } ]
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
                visible: !pk.available; anchors.centerIn: parent; spacing: 8; width: 420
                Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: "PackageKit ist nicht erreichbar"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
                Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.Wrap; text: "Ohne den Paketdienst (packagekit, System-D-Bus) kann hier nichts gesucht oder installiert werden."; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
            }

            // Entdecken
            ColumnLayout {
                visible: pk.available && win.page === 0
                anchors.fill: parent; anchors.margins: Theme.spacingXl; spacing: Theme.spacingLg
                Rectangle { // große Suchpille
                    Layout.fillWidth: true; Layout.preferredHeight: 44; radius: 22
                    color: Theme.colorSurfaceSunken; opacity: 0.92
                    border.width: search.activeFocus ? 1.5 : 1; border.color: search.activeFocus ? Theme.colorFocusRing : Theme.colorBorder
                    NGlyph { id: sg; x: 16; anchors.verticalCenter: parent.verticalCenter; width: 18; height: 18; name: "search"; color: Theme.colorTextTertiary }
                    TextInput {
                        id: search
                        anchors.left: sg.right; anchors.leftMargin: 10; anchors.right: parent.right; anchors.rightMargin: 16; anchors.verticalCenter: parent.verticalCenter
                        color: Theme.colorTextPrimary; clip: true; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg
                        Accessible.name: "Software suchen"
                        focus: true
                        onAccepted: if (text.trim() && !pk.busy) { win.lastQuery = text.trim(); pk.search(win.lastQuery) }
                        Keys.onEscapePressed: { text = ""; win.lastQuery = ""; pk.resolve(win.recommended) }
                        Text { visible: !parent.text; text: "Programme suchen – z. B. Bildbearbeitung, gimp, vlc"; color: Theme.colorTextTertiary; font: parent.font }
                    }
                }
                Text {
                    text: pk.busy && (pk.action === "search" || pk.action === "resolve") ? "Suche läuft …"
                        : win.lastQuery ? (pk.results.length + " Treffer für „" + win.lastQuery + "“") : "Empfohlen"
                    color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold; font.capitalization: Font.AllUppercase; font.letterSpacing: 0.6
                }
                ListView {
                    Layout.fillWidth: true; Layout.fillHeight: true
                    clip: true; spacing: 2
                    model: pk.results
                    delegate: PkgRow { required property var modelData; pkg: modelData; width: ListView.view.width }
                }
            }

            // Updates
            ColumnLayout {
                visible: pk.available && win.page === 1
                anchors.fill: parent; anchors.margins: Theme.spacingXl; spacing: Theme.spacingLg
                RowLayout {
                    Layout.fillWidth: true; spacing: Theme.spacingMd
                    Column {
                        Layout.fillWidth: true; spacing: 2
                        Text { text: pk.updates.length ? pk.updates.length + (pk.updates.length === 1 ? " Update verfügbar" : " Updates verfügbar") : (pk.busy ? "Suche nach Updates …" : "Alles ist aktuell"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold }
                        Text {
                            readonly property int sec: pk.updates.filter(u => u.info === "security").length
                            text: sec ? sec + " davon Sicherheitsupdates" : "Updates kommen aus den Debian-Paketquellen"
                            color: sec ? Theme.colorDanger : Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                    }
                    Rectangle {
                        width: rt.implicitWidth + 32; height: 34; radius: 17; opacity: pk.busy ? 0.4 : 1
                        color: rm.containsMouse ? Theme.colorStateHover : Qt.rgba(1, 1, 1, 0.06); border.width: 1; border.color: Theme.colorBorder
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Text { id: rt; anchors.centerIn: parent; text: "Erneut suchen"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        MouseArea { id: rm; anchors.fill: parent; hoverEnabled: true; enabled: !pk.busy; onClicked: pk.refreshCache() }
                    }
                    Rectangle {
                        visible: pk.updates.length > 0
                        width: ut.implicitWidth + 32; height: 34; radius: 17; opacity: pk.busy ? 0.4 : 1
                        color: um.containsMouse ? Theme.colorAccentHover : Theme.colorAccent
                        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                        Text { id: ut; anchors.centerIn: parent; text: "Alle aktualisieren"; color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                        MouseArea { id: um; anchors.fill: parent; hoverEnabled: true; enabled: !pk.busy; onClicked: pk.updateAll() }
                    }
                }
                Rectangle { // Fortschritt beim Aktualisieren/Suchen
                    visible: pk.busy && (pk.action === "update" || pk.action === "refresh")
                    Layout.fillWidth: true; Layout.preferredHeight: 6; radius: 3; color: Theme.colorSurfaceSunken
                    Rectangle { height: 6; radius: 3; color: Theme.colorAccent; width: parent.width * Math.max(0.04, pk.percentage / 100) }
                }
                ListView {
                    Layout.fillWidth: true; Layout.fillHeight: true; clip: true; spacing: 2
                    model: pk.updates
                    delegate: PkgRow { required property var modelData; pkg: modelData; showAction: false; width: ListView.view.width }
                }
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
