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
        "dpi": qsTr("Empfindlichkeit (DPI)"),
        "dpi-extended": qsTr("Empfindlichkeit (DPI)"),
        "hires-smooth-resolution": qsTr("Feines Scrollen"),
        "hires-smooth-invert": qsTr("Scrollrichtung umkehren"),
        "hires-scroll-mode": qsTr("Feines Scrollen"),
        "smart-shift": qsTr("SmartShift-Schwelle"),
        "scroll-ratchet": qsTr("Mausrad: Rasten oder Freilauf"),
        "thumb-scroll-mode": qsTr("Daumenrad an Apps senden"),
        "thumb-scroll-invert": qsTr("Daumenrad umkehren"),
        "fn-swap": qsTr("F-Tasten ohne Fn"),
        "backlight": qsTr("Tastaturbeleuchtung"),
        "reports": qsTr("Abfragerate"),
        "report_rate": qsTr("Abfragerate"),
        "pointer_speed": qsTr("Zeigergeschwindigkeit"),
        "onboard_profiles": qsTr("Profile im Gerät"),
        "change-host": qsTr("Verbundener Computer"),
        "multiplatform": qsTr("Betriebssystem-Belegung")
    })
    readonly property var descs: ({
        "dpi": qsTr("Wie weit der Zeiger pro Zentimeter Mausbewegung fährt."),
        "dpi-extended": qsTr("Wie weit der Zeiger pro Zentimeter Mausbewegung fährt."),
        "hires-smooth-resolution": qsTr("Mausrad in feinen Schritten statt Zeile für Zeile."),
        "scroll-ratchet": qsTr("Spürbare Rasten oder freies Durchdrehen des Rads."),
        "smart-shift": qsTr("Ab dieser Drehgeschwindigkeit schaltet das Rad in den Freilauf."),
        "fn-swap": qsTr("F1 bis F12 ohne Fn-Taste; Sonderfunktionen dann mit Fn.")
    })
    readonly property var values: ({ "Freespinning": qsTr("Freilauf"), "Ratcheted": qsTr("Rasten"), "True": qsTr("An"), "False": qsTr("Aus") })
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
                page.error = r.ok ? "" : (r.error || qsTr("Konnte nicht gesetzt werden"));
                page.refresh();
            }
        }
    }
    function set(dev, s, v) { ctl.runAsync("logi-set:" + s.name, ["logi", "set", dev.serial, s.name, v]) }
    function isOn(v) { return ["true", "on", "yes", "1"].includes(String(v).toLowerCase()) }

    NGroup {
        title: qsTr("Logitech")
        Layout.fillWidth: true
        visible: !page.logi || page.logi.devices.length === 0
        NRow {
            title: page.logi ? qsTr("Kein Logitech-Gerät gefunden") : qsTr("Logitech-Geräte")
            divider: false
            subtitle: !ctl.installed("solaar") ? qsTr("Solaar fehlt (Paket solaar).")
                : page.error ? page.error
                : page.logi ? qsTr("Empfänger (Unifying/Bolt) einstecken oder die Maus per Bluetooth koppeln.")
                : qsTr("Suche …")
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
                title: devGroup.modelData.kind === "mouse" ? qsTr("Maus") : devGroup.modelData.kind === "keyboard" ? qsTr("Tastatur") : (devGroup.modelData.kind || qsTr("Gerät"))
                divider: devGroup.modelData.settings.length > 0
                subtitle: !devGroup.modelData.online ? qsTr("Nicht verbunden (aus oder schläft)")
                    : devGroup.modelData.battery !== null && devGroup.modelData.battery !== undefined
                        ? qsTr("Akku ") + devGroup.modelData.battery + " %" + (devGroup.modelData.charging ? qsTr(" · lädt") : "")
                        : qsTr("Akkustand unbekannt")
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
        title: qsTr("Tasten, Gesten und Apps")
        Layout.fillWidth: true
        visible: !!page.logi && page.logi.devices.length > 0
        NRow {
            title: qsTr("Tasten belegen und Regeln je App")
            divider: false
            subtitle: qsTr("Öffnet Solaar: Tasten umleiten, Gesten und Regeln (z. B. andere Belegung in einer App).")
            Rectangle {
                width: openLabel.implicitWidth + 28; height: 32; radius: 16
                color: om.containsMouse ? Theme.colorAccentHover : Theme.colorAccent
                Text { id: openLabel; anchors.centerIn: parent; text: qsTr("Solaar öffnen"); color: Theme.colorTextOnAccent; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                MouseArea { id: om; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: ctl.launch("solaar") }
            }
        }
    }
}
