// Browser: Aussehen von Umbra (D-145). Glas, Farbstich und Körnung zeichnet der Compositor
// (`nocta-ctl set browser_*`, ~/.config/nocta/look) und wirken sofort, ohne Neustart des Browsers.
// Suchmaschine: `nocta-ctl browser search` (D-154).
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var look: null
    property var browsers: null
    property string error: ""
    property var search: null
    property string wanted: ""  // gewählt, wartet noch auf den Neustart von Umbra
    property bool searchBusy: false
    property var widevine: null
    property bool widevineBusy: false
    property bool widevineFresh: false  // gerade umgestellt, Umbra muss noch neu starten
    readonly property bool isDefault: !!browsers && browsers.current === "umbra"
    readonly property bool present: ctl.installed("chromium")
    spacing: 16

    function refresh() {
        ctl.runAsync("browser-defaults", ["apps", "defaults"])
        ctl.runAsync("browser-search", ["browser", "search"])
        ctl.runAsync("browser-widevine", ["browser", "widevine"])
    }
    function pickSearch(id, restart) {
        if (id === "other") return
        page.wanted = id
        page.searchBusy = true
        ctl.runAsync("browser-search-set", ["browser", "search", "set", id].concat(restart ? ["restart"] : []))
    }
    function setWidevine(on) {
        page.widevineBusy = true
        ctl.runAsync("browser-widevine-set", ["browser", "widevine", on ? "install" : "remove"])
    }
    function open(url) { ctl.launchWith("umbra", url ? [url] : []) }
    onActiveChanged: if (active) refresh()
    Component.onCompleted: if (active) refresh()

    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "browser-defaults") page.browsers = r && r.ok ? r.categories.find(c => c.id === "browser") || null : null
            else if (tag === "browser-search") page.search = r && r.ok ? r : null
            else if (tag === "browser-search-set") {
                page.searchBusy = false
                if (r && r.needs_restart) { page.error = ""; return }
                page.wanted = ""
                page.error = r && r.ok ? "" : ((r && r.error) || qsTr("Konnte nicht gespeichert werden"))
                page.refresh()
            }
            else if (tag === "browser-widevine") page.widevine = r && r.ok ? r : null
            else if (tag === "browser-widevine-set") {
                page.widevineBusy = false
                page.error = r && r.ok ? "" : ((r && r.error) || qsTr("Konnte nicht gespeichert werden"))
                if (r && r.ok) { page.widevine = r; page.widevineFresh = true }
            }
            else if (tag === "browser-set") {
                page.error = r && r.ok ? "" : ((r && r.error) || qsTr("Konnte nicht gespeichert werden"))
                page.refresh()
            }
        }
    }

    Text {
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: page.present ? qsTr("Umbra ist der Browser von Nocta: Chromium mit Glas-Tabs. Änderungen hier siehst du sofort im offenen Fenster.")
                           : qsTr("Umbra braucht das Paket chromium. Es kommt mit dem nächsten Update oder über das App-Center.")
        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    NGroup {
        visible: !!page.look
        title: qsTr("Aussehen")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Tabs und Lesezeichen")
            subtitle: qsTr("Aktiver Tab, Adressleiste und Lesezeichen als Glas-Pillen oder flach wie bei Chrome.")
            NSelect {
                model: [{ value: "floating", label: qsTr("Schwebend") }, { value: "attached", label: qsTr("Angewachsen") }]
                current: page.look ? page.look.browser_tabs : "floating"
                onPicked: (v) => ctl.set("browser_tabs", v)
            }
        }
        NRow {
            title: qsTr("Glas")
            subtitle: qsTr("Wie durchsichtig Tabs und Adressleiste sind. Ganz links sind sie deckend.")
            Row {
                spacing: 12
                NSlider {
                    id: glass
                    anchors.verticalCenter: parent.verticalCenter
                    implicitWidth: 180
                    from: 0; to: 100; stepSize: 5
                    value: page.look ? page.look.browser_glass : 100
                    onPressedChanged: if (!pressed) ctl.set("browser_glass", Math.round(value).toString())
                    Accessible.name: qsTr("Durchsichtigkeit der Tabs")
                }
                Text { anchors.verticalCenter: parent.verticalCenter; width: 40; horizontalAlignment: Text.AlignRight; text: Math.round(glass.value) + " %"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
            }
        }
        NRow {
            title: qsTr("Farbstich")
            subtitle: qsTr("Färbt das Glas des Browserfensters.")
            NSelect {
                model: [{ value: "none", label: qsTr("Keiner") }, { value: "lagoon", label: qsTr("Lagune") }, { value: "coral", label: qsTr("Koralle") }, { value: "sun", label: qsTr("Sonne") }]
                current: page.look ? page.look.browser_tint : "none"
                onPicked: (v) => ctl.set("browser_tint", v)
            }
        }
        NRow {
            title: qsTr("Körnung")
            subtitle: qsTr("Feines Rauschen im Glas des Browsers. Wie stark, stellst du unter Aussehen → Farben & Glas ein.")
            divider: false
            NSwitch { checked: !!page.look && page.look.browser_grain; onToggled: ctl.set("browser_grain", checked ? "on" : "off") }
        }
    }

    NGroup {
        visible: page.present && !!page.search
        title: qsTr("Suche")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Suchmaschine")
            subtitle: page.searchBusy && page.wanted !== "" ? qsTr("Wird umgestellt …") : !page.search ? "" : page.search.current === "own" ? qsTr("Fragt mehrere Suchmaschinen gleichzeitig, ohne Werbung und ohne Cookies von ihnen. Läuft nur auf diesem Rechner.")
                    : page.search.current === "other" ? page.search.current_name + qsTr(", in Umbra selbst eingestellt.")
                    : qsTr("Gilt für die Adressleiste und die Startseite von Umbra.")
            NSelect {
                enabled: !page.searchBusy
                model: page.search ? page.search.options.concat(page.search.current === "other" ? [{ value: "other", label: page.search.current_name }] : []) : []
                current: page.wanted || (page.search ? page.search.current : "")
                onPicked: (v) => page.pickSearch(v, false)
            }
        }
        // Chromium überschreibt seine Einstellungen beim Beenden, deshalb geht es nur bei geschlossenem Browser
        NRow {
            visible: page.wanted !== "" && !page.searchBusy
            title: qsTr("Umbra kurz neu starten")
            subtitle: qsTr("Umbra ist offen. Deine Tabs kommen gleich wieder, nicht abgeschickte Eingaben gehen verloren.")
            Row {
                spacing: 8
                TextButton { text: qsTr("Abbrechen"); onClicked: page.wanted = "" }
                TextButton { text: qsTr("Neu starten"); onClicked: page.pickSearch(page.wanted, true) }
            }
        }
        NRow {
            visible: !!page.search && page.search.settings_url !== ""
            title: page.search ? qsTr("%1 anpassen").arg(page.search.own_name) : ""
            subtitle: qsTr("Welche Suchmaschinen gefragt werden, Sprache, sichere Suche und mehr.")
            TextButton { text: qsTr("Öffnen"); onClicked: page.open(page.search.settings_url) }
        }
        NRow {
            title: qsTr("Andere Suchmaschinen")
            subtitle: qsTr("Weitere hinzufügen oder auswählen, in Umbra selbst.")
            divider: false
            TextButton { text: qsTr("Öffnen"); onClicked: page.open("chrome://settings/search") }
        }
    }

    NGroup {
        visible: page.present
        title: qsTr("Umbra")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Standardbrowser")
            subtitle: page.isDefault ? qsTr("Links aus anderen Apps öffnen sich in Umbra.") : qsTr("Links aus anderen Apps öffnen sich noch in einem anderen Browser.")
            TextButton { visible: !page.isDefault; text: qsTr("Umbra verwenden"); onClicked: ctl.runAsync("browser-set", ["apps", "default", "browser", "umbra"]) }
        }
        // Widevine ist nicht frei: Es kommt erst auf Klick, direkt von Google
        NRow {
            visible: !!page.widevine && page.widevine.available
            title: qsTr("Netflix und andere geschützte Videos")
            subtitle: page.widevineBusy ? qsTr("Einen Moment …")
                    : page.widevineFresh ? qsTr("Gilt, sobald du Umbra schließt und wieder öffnest.")
                    : page.widevine && page.widevine.installed ? qsTr("Eingerichtet. Umbra hält Googles Kopierschutz Widevine selbst aktuell.")
                    : qsTr("Dafür lädt Nocta Googles Kopierschutz Widevine (22 MB, nicht quelloffen) direkt bei Google. Es gelten dessen Bedingungen.")
            TextButton {
                enabled: !page.widevineBusy
                text: page.widevine && page.widevine.installed ? qsTr("Entfernen") : qsTr("Einrichten")
                onClicked: page.setWidevine(!page.widevine.installed)
            }
        }
        NRow {
            title: qsTr("Erweiterungen")
            subtitle: qsTr("Alles aus dem Chrome Web Store, zum Beispiel uBlock Origin Lite.")
            divider: false
            TextButton { text: qsTr("Web Store öffnen"); onClicked: page.open("https://chromewebstore.google.com/") }
        }
    }
    Text {
        visible: page.error !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: page.error
        color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }
}
