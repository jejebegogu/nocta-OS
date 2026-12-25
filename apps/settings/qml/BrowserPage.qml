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
    readonly property bool isDefault: !!browsers && browsers.current === "umbra"
    readonly property bool present: ctl.installed("chromium")
    spacing: 16

    function refresh() {
        ctl.runAsync("browser-defaults", ["apps", "defaults"])
        ctl.runAsync("browser-search", ["browser", "search"])
    }
    function pickSearch(id, restart) {
        if (id === "other") return
        page.wanted = id
        page.searchBusy = true
        ctl.runAsync("browser-search-set", ["browser", "search", "set", id].concat(restart ? ["restart"] : []))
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
                page.error = r && r.ok ? "" : ((r && r.error) || "Konnte nicht gespeichert werden")
                page.refresh()
            }
            else if (tag === "browser-set") {
                page.error = r && r.ok ? "" : ((r && r.error) || "Konnte nicht gespeichert werden")
                page.refresh()
            }
        }
    }

    Text {
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: page.present ? "Umbra ist der Browser von Nocta: Chromium mit Glas-Tabs. Änderungen hier siehst du sofort im offenen Fenster."
                           : "Umbra braucht das Paket chromium. Es kommt mit dem nächsten Update oder über das App-Center."
        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    NGroup {
        visible: !!page.look
        title: "Aussehen"
        Layout.fillWidth: true
        NRow {
            title: "Tabs und Lesezeichen"
            subtitle: "Aktiver Tab, Adressleiste und Lesezeichen als Glas-Pillen oder flach wie bei Chrome."
            NSelect {
                model: [{ value: "floating", label: "Schwebend" }, { value: "attached", label: "Angewachsen" }]
                current: page.look ? page.look.browser_tabs : "floating"
                onPicked: (v) => ctl.set("browser_tabs", v)
            }
        }
        NRow {
            title: "Glas"
            subtitle: "Wie durchsichtig Tabs und Adressleiste sind. Ganz links sind sie deckend."
            Row {
                spacing: 12
                NSlider {
                    id: glass
                    anchors.verticalCenter: parent.verticalCenter
                    implicitWidth: 180
                    from: 0; to: 100; stepSize: 5
                    value: page.look ? page.look.browser_glass : 100
                    onPressedChanged: if (!pressed) ctl.set("browser_glass", Math.round(value).toString())
                    Accessible.name: "Durchsichtigkeit der Tabs"
                }
                Text { anchors.verticalCenter: parent.verticalCenter; width: 40; horizontalAlignment: Text.AlignRight; text: Math.round(glass.value) + " %"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
            }
        }
        NRow {
            title: "Farbstich"
            subtitle: "Färbt das Glas des Browserfensters."
            NSelect {
                model: [{ value: "none", label: "Keiner" }, { value: "lagoon", label: "Lagune" }, { value: "coral", label: "Koralle" }, { value: "sun", label: "Sonne" }]
                current: page.look ? page.look.browser_tint : "none"
                onPicked: (v) => ctl.set("browser_tint", v)
            }
        }
        NRow {
            title: "Körnung"
            subtitle: "Feines Rauschen im Glas des Browsers. Wie stark, stellst du unter Anzeige → Glas ein."
            divider: false
            NSwitch { checked: !!page.look && page.look.browser_grain; onToggled: ctl.set("browser_grain", checked ? "on" : "off") }
        }
    }

    NGroup {
        visible: page.present && !!page.search
        title: "Suche"
        Layout.fillWidth: true
        NRow {
            title: "Suchmaschine"
            subtitle: page.searchBusy && page.wanted !== "" ? "Wird umgestellt …" : !page.search ? "" : page.search.current === "own" ? "Fragt mehrere Suchmaschinen gleichzeitig, ohne Werbung und ohne Cookies von ihnen. Läuft nur auf diesem Rechner."
                    : page.search.current === "other" ? page.search.current_name + ", in Umbra selbst eingestellt."
                    : "Gilt für die Adressleiste und die Startseite von Umbra."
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
            title: "Umbra kurz neu starten"
            subtitle: "Umbra ist offen. Deine Tabs kommen gleich wieder, nicht abgeschickte Eingaben gehen verloren."
            Row {
                spacing: 8
                TextButton { text: "Abbrechen"; onClicked: page.wanted = "" }
                TextButton { text: "Neu starten"; onClicked: page.pickSearch(page.wanted, true) }
            }
        }
        NRow {
            visible: !!page.search && page.search.settings_url !== ""
            title: page.search ? page.search.own_name + " anpassen" : ""
            subtitle: "Welche Suchmaschinen gefragt werden, Sprache, sichere Suche und mehr."
            TextButton { text: "Öffnen"; onClicked: page.open(page.search.settings_url) }
        }
        NRow {
            title: "Andere Suchmaschinen"
            subtitle: "Weitere hinzufügen oder auswählen, in Umbra selbst."
            divider: false
            TextButton { text: "Öffnen"; onClicked: page.open("chrome://settings/search") }
        }
    }

    NGroup {
        visible: page.present
        title: "Umbra"
        Layout.fillWidth: true
        NRow {
            title: "Standardbrowser"
            subtitle: page.isDefault ? "Links aus anderen Apps öffnen sich in Umbra." : "Links aus anderen Apps öffnen sich noch in einem anderen Browser."
            TextButton { visible: !page.isDefault; text: "Umbra verwenden"; onClicked: ctl.runAsync("browser-set", ["apps", "default", "browser", "umbra"]) }
        }
        NRow {
            title: "Erweiterungen"
            subtitle: "Alles aus dem Chrome Web Store, zum Beispiel uBlock Origin Lite."
            divider: false
            TextButton { text: "Web Store öffnen"; onClicked: page.open("https://chromewebstore.google.com/") }
        }
    }
    Text {
        visible: page.error !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: page.error
        color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }
}
