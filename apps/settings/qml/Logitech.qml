// Logitech-Mäuse und -Tastaturen (D-059) statt Logi Options+: Geräte mit Akku und den
// Einstellungen, die das Gerät meldet (Schalter, Auswahl wie DPI). Daten aus `nocta-ctl logi`
// (Solaar). Tasten, Gesten und Regeln je App öffnen Solaars eigenes Fenster.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var logi: null
    property string error: ""
    spacing: 16
    // Deutsche Namen für häufige Solaar-Einstellungen; andere behalten Solaars Bezeichnung
    readonly property var names: ({
        "dpi": "Empfindlichkeit (DPI)",
        "dpi-extended": "Empfindlichkeit (DPI)",
        "hires-smooth-resolution": "Feines Scrollen",
        "hires-smooth-invert": "Scrollrichtung umkehren",
        "hires-scroll-mode": "Feines Scrollen",
        "smart-shift": "SmartShift-Schwelle",
        "scroll-ratchet": "Mausrad: Rasten oder Freilauf",
        "thumb-scroll-mode": "Daumenrad an Apps senden",
        "thumb-scroll-invert": "Daumenrad umkehren",
        "fn-swap": "F-Tasten ohne Fn",
        "backlight": "Tastaturbeleuchtung",
        "reports": "Abfragerate",
        "report_rate": "Abfragerate",
        "pointer_speed": "Zeigergeschwindigkeit",
        "onboard_profiles": "Profile im Gerät",
        "change-host": "Verbundener Computer",
        "multiplatform": "Betriebssystem-Belegung"
    })
    readonly property var descs: ({
        "dpi": "Wie weit der Zeiger pro Zentimeter Mausbewegung fährt.",
        "dpi-extended": "Wie weit der Zeiger pro Zentimeter Mausbewegung fährt.",
        "hires-smooth-resolution": "Mausrad in feinen Schritten statt Zeile für Zeile.",
        "scroll-ratchet": "Spürbare Rasten oder freies Durchdrehen des Rads.",
        "smart-shift": "Ab dieser Drehgeschwindigkeit schaltet das Rad in den Freilauf.",
        "fn-swap": "F1 bis F12 ohne Fn-Taste; Sonderfunktionen dann mit Fn."
    })
    readonly property var values: ({ "Freespinning": "Freilauf", "Ratcheted": "Rasten", "True": "An", "False": "Aus" })
    function refresh() { ctl.runAsync("logi", ["logi"]) }
    onActiveChanged: if (active) refresh()
    Timer { interval: 15000; repeat: true; running: page.active; onTriggered: page.refresh() }
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "logi") {
                page.logi = r && r.ok ? r : null;
                page.error = r && !r.ok ? (r.error || "") : "";
            } else if (tag.startsWith("logi-set:")) {
                page.error = r.ok ? "" : (r.error || "Konnte nicht gesetzt werden");
                page.refresh();
            }
        }
    }
    function set(dev, s, v) { ctl.runAsync("logi-set:" + s.name, ["logi", "set", dev.serial, s.name, v]) }
    function isOn(v) { return ["true", "on", "yes", "1"].includes(String(v).toLowerCase()) }

    NGroup {
        title: "Logitech"
        Layout.fillWidth: true
        visible: !page.logi || page.logi.devices.length === 0
        NRow {
            title: page.logi ? "Kein Logitech-Gerät gefunden" : "Logitech-Geräte"
            divider: false
            subtitle: !ctl.installed("solaar") ? "Solaar fehlt (Paket solaar)."
                : page.error ? page.error
                : page.logi ? "Empfänger (Unifying/Bolt) einstecken oder die Maus per Bluetooth koppeln."
                : "Suche …"
        }
    }

    Repeater {
        model: page.logi ? page.logi.devices : []
        NGroup {
            id: devGroup
            required property var modelData
            Layout.fillWidth: true
            title: modelData.name
            NRow {
                title: devGroup.modelData.kind === "mouse" ? "Maus" : devGroup.modelData.kind === "keyboard" ? "Tastatur" : (devGroup.modelData.kind || "Gerät")
                divider: devGroup.modelData.settings.length > 0
                subtitle: !devGroup.modelData.online ? "Nicht verbunden (aus oder schläft)"
                    : devGroup.modelData.battery !== null && devGroup.modelData.battery !== undefined
                        ? "Akku " + devGroup.modelData.battery + " %" + (devGroup.modelData.charging ? " · lädt" : "")
                        : "Akkustand unbekannt"
            }
            Repeater {
                model: devGroup.modelData.settings.filter(s => s.kind !== "other" && s.value !== null)
                NRow {
                    id: setRow
                    required property var modelData
                    required property int index
                    title: page.names[modelData.name] || modelData.label
                    subtitle: page.descs[modelData.name] || (page.names[modelData.name] ? "" : modelData.description)
                    divider: index < devGroup.modelData.settings.filter(s => s.kind !== "other" && s.value !== null).length - 1
                    // Nur ein Bedienelement je Zeile (ein unsichtbares würde Platz belegen)
                    Loader {
                        sourceComponent: setRow.modelData.kind === "toggle" ? toggle : choice
                        Component {
                            id: toggle
                            NSwitch {
                                checked: page.isOn(setRow.modelData.value)
                                onToggled: page.set(devGroup.modelData, setRow.modelData, checked ? "true" : "false")
                            }
                        }
                        Component {
                            id: choice
                            NSelect {
                                model: setRow.modelData.choices.map(c => ({ value: c, label: page.values[c] || c }))
                                current: setRow.modelData.value || ""
                                onPicked: (v) => page.set(devGroup.modelData, setRow.modelData, v)
                            }
                        }
                    }
                }
            }
        }
    }

    NGroup {
        title: "Tasten, Gesten und Apps"
        Layout.fillWidth: true
        visible: !!page.logi && page.logi.devices.length > 0
        NRow {
            title: "Tasten belegen und Regeln je App"
            divider: false
            subtitle: "Öffnet Solaar: Tasten umleiten, Gesten und Regeln (z. B. andere Belegung in einer App)."
            Rectangle {
                width: openLabel.implicitWidth + 28; height: 32; radius: 16
                color: om.containsMouse ? Theme.colorAccentHover : Theme.colorAccent
                Text { id: openLabel; anchors.centerIn: parent; text: "Solaar öffnen"; color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                MouseArea { id: om; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: ctl.launch("solaar") }
            }
        }
    }
}
