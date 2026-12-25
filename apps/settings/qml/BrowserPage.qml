// Browser: Aussehen von Umbra (D-145). Glas, Farbstich und Körnung zeichnet der Compositor
// (`nocta-ctl set browser_*`, ~/.config/nocta/look) und wirken sofort, ohne Neustart des Browsers.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var look: null
    property var browsers: null
    property string error: ""
    readonly property bool isDefault: !!browsers && browsers.current === "umbra"
    readonly property bool present: ctl.installed("chromium")
    spacing: 16

    function refresh() { ctl.runAsync("browser-defaults", ["apps", "defaults"]) }
    function open(url) { ctl.launchWith("umbra", url ? [url] : []) }
    onActiveChanged: if (active) refresh()
    Component.onCompleted: if (active) refresh()

    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "browser-defaults") page.browsers = r && r.ok ? r.categories.find(c => c.id === "browser") || null : null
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
            subtitle: "Der aktive Tab und die Lesezeichen schweben als Glas-Pillen oder sitzen flach wie bei Chrome."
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
            TextButton { text: "Web Store öffnen"; onClicked: page.open("https://chromewebstore.google.com/") }
        }
        NRow {
            title: "Suchmaschine"
            subtitle: "Vorgabe ist DuckDuckGo. Ändern geht in Umbra selbst."
            divider: false
            TextButton { text: "Öffnen"; onClicked: page.open("chrome://settings/search") }
        }
    }
    Text {
        visible: page.error !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: page.error
        color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }
}
