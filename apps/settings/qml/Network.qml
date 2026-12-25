// Netzwerk (D-051): WLAN an/aus, Netze in Reichweite mit Signal und Schloss, Verbinden mit
// Passwort, Trennen, Vergessen; Kabelverbindung. Daten aus `nocta-ctl wifi` (NetworkManager).
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var wifi: null
    property string open: ""          // SSID, deren Passwortfeld offen ist
    property string busy: ""          // SSID, mit der gerade verbunden wird
    property var errors: ({})         // SSID → Meldung
    spacing: 16
    function refresh(rescan) {
        ctl.runAsync(rescan ? "wifi-rescan" : "wifi", rescan ? ["wifi", "rescan"] : ["wifi"])
    }
    onActiveChanged: if (active) refresh(true)
    Timer { interval: 8000; repeat: true; running: page.active && page.busy === ""; onTriggered: page.refresh(false) }
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "wifi" || tag === "wifi-rescan") {
                page.wifi = (r && r.networks !== undefined) ? r : null;
            } else if (tag.startsWith("connect:")) {
                const ssid = tag.slice(8);
                const e = Object.assign({}, page.errors);
                if (r.ok) { delete e[ssid]; page.open = "" } else e[ssid] = r.message || r.error || "Verbindung fehlgeschlagen";
                page.errors = e;
                page.busy = "";
                page.refresh(false);
            } else {
                page.refresh(false);
            }
        }
    }
    function connectTo(ssid, pw) {
        busy = ssid;
        ctl.runAsync("connect:" + ssid, ["wifi", "connect", ssid], pw || "");
    }
    function bars(signal) { return signal >= 75 ? 4 : signal >= 50 ? 3 : signal >= 25 ? 2 : 1 }

    component Act: Rectangle {
        id: act
        property string text
        property bool primary: false
        signal clicked()
        implicitWidth: t.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 30; radius: Theme.radiusMd
        opacity: enabled ? 1 : 0.45
        color: primary ? (m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
             : (m.pressed ? Theme.colorStatePressed : m.containsMouse ? Qt.rgba(1, 1, 1, 0.12) : Qt.rgba(1, 1, 1, 0.07))
        border.width: primary ? 0 : 1; border.color: Theme.colorEdgeLightSoft
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Text {
            id: t; anchors.centerIn: parent; text: act.text
            color: act.primary ? Theme.colorTextOnAccent : Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
        }
        MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; enabled: act.enabled; cursorShape: Qt.PointingHandCursor; onClicked: act.clicked() }
    }

    // Signalstärke als vier Balken
    component Bars: Row {
        property int level: 0
        spacing: 2
        Repeater {
            model: 4
            Rectangle {
                required property int index
                width: 3; height: 4 + index * 3; radius: 1
                anchors.bottom: parent ? parent.bottom : undefined
                color: index < level ? Theme.colorTextPrimary : Qt.rgba(1, 1, 1, 0.18)
            }
        }
    }

    NGroup {
        title: "Kabel"
        visible: !!page.wifi && page.wifi.wired.length > 0
        Layout.fillWidth: true
        Repeater {
            model: page.wifi ? page.wifi.wired : []
            delegate: NRow {
                required property var modelData
                title: modelData.connected ? (modelData.connection || "Kabelverbindung") : "Kabel nicht verbunden"
                subtitle: modelData.device + (modelData.connected ? " · verbunden" : "")
                divider: false
            }
        }
    }

    NGroup {
        title: "WLAN"
        Layout.fillWidth: true
        NRow {
            title: "WLAN"
            subtitle: !page.wifi ? "NetworkManager (nmcli) nicht gefunden" : (page.wifi.enabled ? "Eingeschaltet" : "Ausgeschaltet")
            divider: !!page.wifi && page.wifi.enabled
            NSwitch {
                enabled: !!page.wifi
                checked: !!page.wifi && page.wifi.enabled
                onToggled: { ctl.set("wifi", checked ? "on" : "off"); page.refresh(true) }
            }
        }
        NRow {
            visible: !!page.wifi && page.wifi.enabled && page.wifi.networks.length === 0
            title: !page.wifi ? "" : page.wifi.device === "missing" ? "Keine WLAN-Karte erkannt"
                : page.wifi.device === "unavailable" ? "WLAN-Karte ist nicht bereit" : "Suche nach Netzen …"
            subtitle: !page.wifi ? "" : page.wifi.device === "missing" ? "Nocta findet kein WLAN-Gerät. Vielleicht fehlt der Treiber."
                : page.wifi.device === "unavailable" ? "Die Karte ist da, kann aber nicht nach Netzen suchen."
                : "Keine Netze in Reichweite gefunden."
            divider: false
        }
        Repeater {
            model: page.wifi && page.wifi.enabled ? page.wifi.networks : []
            delegate: ColumnLayout {
                id: netRow
                required property var modelData
                required property int index
                Layout.fillWidth: true
                spacing: 0
                readonly property bool isOpen: page.open === modelData.ssid
                readonly property bool isBusy: page.busy === modelData.ssid
                NRow {
                    Layout.fillWidth: true
                    title: netRow.modelData.ssid
                    subtitle: netRow.isBusy ? "Verbinde …"
                        : (page.errors[netRow.modelData.ssid] || (netRow.modelData.active ? "Verbunden" : (netRow.modelData.known ? "Gespeichert" : (netRow.modelData.security ? "Gesichert · " + netRow.modelData.security : "Offen"))))
                    divider: !netRow.isOpen && netRow.index < page.wifi.networks.length - 1
                    RowLayout {
                        spacing: 12
                        NGlyph { visible: netRow.modelData.security !== ""; width: 14; height: 14; name: "lock"; color: Theme.colorTextTertiary }
                        Bars { level: page.bars(netRow.modelData.signal); height: 13 }
                        Act {
                            visible: netRow.modelData.active
                            text: "Trennen"
                            onClicked: ctl.runAsync("disconnect", ["wifi", "disconnect"])
                        }
                        Act {
                            visible: !netRow.modelData.active && netRow.modelData.known
                            text: "Vergessen"
                            onClicked: ctl.runAsync("forget", ["wifi", "forget", netRow.modelData.ssid])
                        }
                        Act {
                            visible: !netRow.modelData.active
                            enabled: page.busy === ""
                            primary: true
                            text: "Verbinden"
                            onClicked: {
                                if (netRow.modelData.security === "" || netRow.modelData.known) page.connectTo(netRow.modelData.ssid, "")
                                else { page.open = netRow.isOpen ? "" : netRow.modelData.ssid; pw.text = ""; pw.forceActiveFocus() }
                            }
                        }
                    }
                }
                // Passwortfeld klappt unter dem Netz auf
                RowLayout {
                    visible: netRow.isOpen
                    Layout.fillWidth: true
                    Layout.leftMargin: 16; Layout.rightMargin: 16; Layout.bottomMargin: 12
                    spacing: 10
                    NTextField {
                        id: pw
                        Layout.fillWidth: true
                        echoMode: show.checked ? TextInput.Normal : TextInput.Password
                        placeholderText: "Passwort für " + netRow.modelData.ssid
                        onAccepted: if (text.length > 0) page.connectTo(netRow.modelData.ssid, text)
                    }
                    NSwitch { id: show }
                    Text { text: "Anzeigen"; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                    Act {
                        primary: true
                        text: netRow.isBusy ? "Verbinde …" : "Verbinden"
                        enabled: pw.text.length > 0 && page.busy === ""
                        onClicked: page.connectTo(netRow.modelData.ssid, pw.text)
                    }
                }
            }
        }
    }
}
