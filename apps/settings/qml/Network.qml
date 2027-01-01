// Netzwerk (D-051, D-148): WLAN an/aus, neu suchen, Netze in Reichweite mit Signal und Schloss,
// Verbinden mit Passwort oder Benutzername (Schulnetz), Netz von Hand (SSID), Anmeldeseite im
// Browser, Trennen, Vergessen; Kabelverbindung. Daten aus `nocta-ctl wifi` (NetworkManager).
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var wifi: null
    property string open: ""          // SSID, deren Passwortfeld offen ist
    property string details: ""       // SSID, deren Angaben offen sind (WifiInfo.qml)
    property bool manual: false       // Formular „Anderes Netz“ offen
    property string manualError: ""
    property string linkError: ""
    property string busy: ""          // SSID, mit der gerade verbunden wird
    property bool scanning: false
    property string problem: ""       // warum es keine Daten gibt; leer = noch keine Antwort
    property int misses: 0            // Abfragen hintereinander ohne Daten
    property int lacking: 0           // Abfragen hintereinander ohne IPv4-Adresse; gleich nach dem Verbinden normal
    property string renewError: ""
    property var pending: null        // neue Liste, die auf das Schließen des Passwortfelds wartet
    property var errors: ({})         // SSID → Meldung
    readonly property bool on: !!wifi && wifi.enabled
    readonly property bool cardReady: on && wifi.device === "ready"
    // Aufgeklapptes Formular: Die Seite soll so weit rollen, dass es ganz zu sehen ist
    signal reveal(var item)
    // Ein Verbindungsversuch ist vorbei; das Passwortfeld markiert seinen Inhalt zum Überschreiben
    signal rejected(string ssid)
    spacing: 16
    // Erst der Zustand, der sofort da ist, dann die Suche: Sie dauert auf echten Karten viele Sekunden
    function start() {
        scanning = true;
        ctl.runAsync("wifi-now", ["wifi", "now"]);
    }
    function refresh(rescan) {
        if (rescan) scanning = true;
        ctl.runAsync(rescan ? "wifi-rescan" : "wifi", rescan ? ["wifi", "rescan"] : ["wifi"])
    }
    // Nach jeder Änderung: nur der Zustand, ohne auf eine Suche zu warten
    function peek() { ctl.runAsync("wifi-peek", ["wifi", "now"]) }
    function fail(ssid, message) {
        const e = Object.assign({}, errors);
        if (message === "") delete e[ssid]; else e[ssid] = message;
        errors = e;
    }
    // Eine neue Liste baut alle Zeilen neu. Solange jemand ein Passwort tippt oder Angaben liest, wartet sie
    function show(r) {
        if (open !== "" || details !== "") { pending = r; return }
        pending = null;
        if (JSON.stringify(r) !== JSON.stringify(wifi)) wifi = r;
    }
    onOpenChanged: if (pending) show(pending)
    onDetailsChanged: if (pending) show(pending)
    // Eine einzelne missglückte Abfrage wirft die Anzeige nicht weg, erst die zweite in Folge
    function take(r) {
        if (r.networks !== undefined) { misses = 0; problem = ""; lacking = r.no_ipv4 ? lacking + 1 : 0; show(r); return }
        misses++;
        problem = r.error || qsTr("NetworkManager antwortet nicht");
        if (misses > 1) { pending = null; wifi = null }
    }
    onActiveChanged: { if (active && !scanning) start(); if (!active) details = "" }
    // Meist nur nachsehen, seltener suchen. Während einer Suche erscheint so auch, was sie schon gefunden hat
    Timer {
        property int round: 0
        interval: page.scanning ? 2000 : 5000
        repeat: true; running: page.active && page.busy === ""
        onTriggered: if (!page.scanning && ++round % 6 === 0) page.refresh(false); else page.peek()
    }
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "wifi-now") {
                page.take(r);
                if (r.networks !== undefined && r.enabled) page.refresh(true);
                else page.scanning = false;
            } else if (tag === "wifi" || tag === "wifi-rescan" || tag === "wifi-peek") {
                if (tag === "wifi-rescan") page.scanning = false;
                page.take(r);
            } else if (tag.startsWith("wifi-connect:")) {
                const ssid = tag.slice(13);
                const message = r.ok ? "" : (r.message || r.error || qsTr("Verbindung fehlgeschlagen"));
                page.fail(ssid, message);
                page.busy = "";
                if (page.manual) { page.manualError = message; if (r.ok) page.manual = false }
                else if (r.ok) page.open = "";
                // Gespeichertes Passwort falsch: gleich ein neues eingeben lassen
                else if (r.password && page.open === "") page.open = ssid;
                page.rejected(ssid);
                page.peek();
                // Anmeldeseite nötig? Die Prüfung läuft erst, wenn die Verbindung steht
                if (r.ok) ctl.runAsync("wifi-portal", ["wifi", "portal"]);
            } else if (tag === "wifi-link") {
                page.linkError = r.ok ? "" : (r.error || qsTr("Umschalten fehlgeschlagen"));
                // Schalter zeigt wieder, was wirklich gilt
                if (!r.ok && page.wifi) page.wifi = Object.assign({}, page.wifi);
                page.peek();
            } else if (tag.startsWith("wifi-forget:")) {
                page.fail(tag.slice(12), r.ok ? "" : (r.error || qsTr("Vergessen fehlgeschlagen")));
                page.peek();
            } else if (tag === "wifi-renew") {
                page.renewError = r.ok ? "" : r.error;
                page.peek();
            } else if (tag.startsWith("wifi-")) {
                page.peek();
            }
        }
    }
    function connectTo(ssid, pw) {
        busy = ssid; details = ""; fail(ssid, "");
        ctl.runAsync("wifi-connect:" + ssid, ["wifi", "connect", ssid], pw || "");
    }
    // Angaben aus JoinForm; das Passwort geht über die Standardeingabe
    function join(data) {
        busy = data.ssid; manualError = ""; fail(data.ssid, "");
        ctl.runAsync("wifi-connect:" + data.ssid, ["wifi", "join"], JSON.stringify(data));
    }
    function bars(signal) { return signal >= 75 ? 4 : signal >= 50 ? 3 : signal >= 25 ? 2 : 1 }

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
        visible: !!page.wifi && page.wifi.portal === true
        Layout.fillWidth: true
        NRow {
            title: qsTr("Anmeldung nötig")
            subtitle: qsTr("Internet gibt es hier erst nach der Anmeldung im Browser.")
            divider: false
            TextButton { primary: true; text: qsTr("Anmeldeseite öffnen"); onClicked: ctl.runAsync("wifi-portal-open", ["wifi", "portal", "open"]) }
        }
    }

    // Verbunden, aber nur mit IPv6 (D-252)
    NGroup {
        visible: page.lacking > 1
        Layout.fillWidth: true
        NRow {
            title: qsTr("Keine IPv4-Adresse")
            subtitle: page.renewError || qsTr("Der Router hat keine vergeben. Manche Seiten, zum Beispiel GitHub, sind so nicht erreichbar. Nocta versucht es von selbst weiter.")
            divider: false
            TextButton { text: qsTr("Neu verbinden"); onClicked: ctl.runAsync("wifi-renew", ["wifi", "renew"]) }
        }
    }

    NGroup {
        title: qsTr("Kabel")
        visible: !!page.wifi && page.wifi.wired.length > 0
        Layout.fillWidth: true
        Repeater {
            model: page.wifi ? page.wifi.wired : []
            delegate: NRow {
                required property var modelData
                title: modelData.connected ? (modelData.connection || qsTr("Kabelverbindung")) : qsTr("Kabel nicht verbunden")
                subtitle: modelData.device + (modelData.connected ? qsTr(" · verbunden") : "")
                divider: false
            }
        }
    }

    // Kabel oder WLAN, wenn beides verbunden ist (D-212)
    NGroup {
        visible: !!page.wifi && page.wifi.device !== "missing"
        Layout.fillWidth: true
        NRow {
            title: qsTr("WLAN bevorzugen")
            subtitle: page.linkError !== "" ? page.linkError
                : (page.wifi && page.wifi.link === "wifi" ? qsTr("WLAN hat Vorrang vor Ethernet.") : qsTr("Ethernet hat Vorrang vor WLAN."))
                  + " " + qsTr("Fällt eins aus, übernimmt das andere.")
                  + (page.wifi && page.wifi.primary === "wired" ? "\n" + qsTr("Internet läuft gerade über Ethernet.")
                     : page.wifi && page.wifi.primary === "wifi" ? "\n" + qsTr("Internet läuft gerade über WLAN.") : "")
            divider: false
            NSwitch {
                checked: !!page.wifi && page.wifi.link === "wifi"
                onToggled: ctl.runAsync("wifi-link", ["wifi", "link", checked ? "wifi" : "wired"])
            }
        }
    }

    NGroup {
        title: qsTr("WLAN")
        Layout.fillWidth: true
        NRow {
            title: qsTr("WLAN")
            subtitle: !page.wifi ? (page.problem || qsTr("Wird abgefragt …")) : (page.wifi.enabled ? qsTr("Eingeschaltet") : qsTr("Ausgeschaltet"))
            divider: page.on
            NSwitch {
                enabled: !!page.wifi
                checked: !!page.wifi && page.wifi.enabled
                onToggled: { ctl.set("wifi", checked ? "on" : "off"); page.start() }
            }
        }
        NRow {
            visible: page.on
            readonly property int count: page.on ? page.wifi.networks.length : 0
            title: !page.on || page.cardReady ? qsTr("Netze in Reichweite")
                : page.wifi.device === "missing" ? qsTr("Keine WLAN-Karte erkannt") : qsTr("WLAN-Karte ist nicht bereit")
            subtitle: !page.on ? "" : page.wifi.device === "missing" ? qsTr("Nocta findet kein WLAN-Gerät. Vielleicht fehlt der Treiber.")
                : page.wifi.device === "unavailable" ? qsTr("Die Karte ist da, kann aber nicht nach Netzen suchen.")
                : page.scanning ? qsTr("Suche nach Netzen …")
                : count === 0 ? qsTr("Keine Netze gefunden.") : count === 1 ? qsTr("1 Netz gefunden") : count + qsTr(" Netze gefunden")
            TextButton {
                text: page.scanning ? qsTr("Sucht …") : qsTr("Neu suchen")
                enabled: !page.scanning && page.busy === ""
                onClicked: page.refresh(true)
            }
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
                readonly property bool showsDetails: page.details === modelData.ssid
                NRow {
                    Layout.fillWidth: true
                    title: netRow.modelData.ssid
                    subtitle: netRow.isBusy ? qsTr("Verbinde …")
                        : ((netRow.isOpen ? "" : page.errors[netRow.modelData.ssid]) || (netRow.modelData.active ? qsTr("Verbunden") : (netRow.modelData.known ? qsTr("Gespeichert") : (netRow.modelData.enterprise ? qsTr("Anmeldung mit Benutzername · ") + netRow.modelData.security : netRow.modelData.security ? qsTr("Gesichert · ") + netRow.modelData.security : qsTr("Offen")))))
                    divider: !netRow.isOpen
                    RowLayout {
                        spacing: 12
                        NGlyph { visible: netRow.modelData.security !== ""; width: 14; height: 14; name: "lock"; color: Theme.colorTextTertiary }
                        Bars { level: page.bars(netRow.modelData.signal); height: 13 }
                        TextButton {
                            visible: !netRow.isOpen
                            text: netRow.showsDetails ? qsTr("Schließen") : qsTr("Infos")
                            onClicked: page.details = netRow.showsDetails ? "" : netRow.modelData.ssid
                        }
                        TextButton {
                            visible: netRow.modelData.active
                            text: qsTr("Trennen")
                            onClicked: { page.details = ""; ctl.runAsync("wifi-disconnect", ["wifi", "disconnect"]) }
                        }
                        TextButton {
                            // Das Formular fürs Schulnetz hat eigene Knöpfe
                            visible: !netRow.modelData.active && !(netRow.isOpen && netRow.modelData.enterprise)
                            enabled: page.busy === ""
                            primary: !netRow.isOpen
                            text: netRow.isOpen ? qsTr("Abbrechen") : qsTr("Verbinden")
                            onClicked: {
                                if (netRow.isOpen) { page.fail(netRow.modelData.ssid, ""); page.open = "" }
                                else if (netRow.modelData.security === "" || netRow.modelData.known) page.connectTo(netRow.modelData.ssid, "")
                                else { page.details = ""; page.manual = false; page.open = netRow.modelData.ssid }
                            }
                        }
                    }
                }
                Loader {
                    active: netRow.showsDetails
                    visible: active
                    Layout.fillWidth: true
                    Layout.leftMargin: Theme.spacingLg
                    onLoaded: page.reveal(this)
                    sourceComponent: WifiInfo {
                        ssid: netRow.modelData.ssid
                        onForgot: { page.details = ""; ctl.runAsync("wifi-forget:" + netRow.modelData.ssid, ["wifi", "forget", netRow.modelData.ssid]) }
                    }
                }
                // Passwortfeld klappt unter dem Netz auf, jedes Mal frisch und leer
                Loader {
                    active: netRow.isOpen && !netRow.modelData.enterprise
                    visible: active
                    Layout.fillWidth: true
                    onLoaded: page.reveal(this)
                    sourceComponent: ColumnLayout {
                        spacing: 6
                        Component.onCompleted: pw.forceActiveFocus()
                        Connections {
                            target: page
                            function onRejected(ssid) { if (ssid === netRow.modelData.ssid) { pw.forceActiveFocus(); pw.selectAll() } }
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            Layout.leftMargin: 16; Layout.rightMargin: 16
                            Layout.bottomMargin: wrong.visible ? 0 : 12
                            spacing: 10
                            NTextField {
                                id: pw
                                Layout.fillWidth: true
                                echoMode: show.checked ? TextInput.Normal : TextInput.Password
                                placeholderText: qsTr("Passwort für ") + netRow.modelData.ssid
                                readOnly: netRow.isBusy
                                onTextEdited: page.fail(netRow.modelData.ssid, "")
                                onAccepted: if (text.length > 0 && page.busy === "") page.connectTo(netRow.modelData.ssid, text)
                            }
                            NSwitch { id: show; Accessible.name: qsTr("Passwort anzeigen") }
                            Text { text: qsTr("Anzeigen"); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
                            TextButton {
                                primary: true
                                text: netRow.isBusy ? qsTr("Verbinde …") : qsTr("Verbinden")
                                enabled: pw.text.length > 0 && page.busy === ""
                                onClicked: page.connectTo(netRow.modelData.ssid, pw.text)
                            }
                        }
                        Text {
                            id: wrong
                            visible: text !== ""
                            text: page.errors[netRow.modelData.ssid] || ""
                            Layout.fillWidth: true
                            Layout.leftMargin: 28; Layout.rightMargin: 16; Layout.bottomMargin: 12
                            wrapMode: Text.Wrap; color: Theme.colorDanger
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                        }
                    }
                }
                // Schulnetz, Uni, Firma: Benutzername und Passwort
                Loader {
                    active: netRow.isOpen && netRow.modelData.enterprise === true
                    visible: active
                    Layout.fillWidth: true
                    onLoaded: page.reveal(this)
                    sourceComponent: JoinForm {
                        ssid: netRow.modelData.ssid
                        busy: netRow.isBusy
                        error: page.errors[netRow.modelData.ssid] || ""
                        onSubmitted: (data) => page.join(data)
                        onCanceled: page.open = ""
                    }
                }
            }
        }
        // Welches bekannte Netz gewinnt beim automatischen Verbinden?
        NRow {
            visible: page.on
            title: qsTr("Automatisch verbinden mit")
            subtitle: qsTr("Gilt, wenn mehrere gespeicherte Netze in Reichweite sind. Einzelne Netze schaltest du unter „Infos“ ab.")
            NSelect {
                model: [{ value: "last", label: qsTr("Zuletzt benutztem Netz") }, { value: "best", label: qsTr("Bestem Netz (stärkstes Signal)") }]
                current: page.wifi ? page.wifi.prefer : "last"
                onPicked: (v) => ctl.runAsync("wifi-prefer", ["wifi", "prefer", v])
            }
        }
        NRow {
            visible: page.cardReady
            title: qsTr("Anderes Netz")
            subtitle: qsTr("Versteckt oder nicht in der Liste? Netzwerknamen (SSID) selbst eingeben.")
            divider: page.manual
            TextButton {
                visible: !page.manual
                text: qsTr("SSID eingeben")
                onClicked: { page.open = ""; page.manualError = ""; page.manual = true }
            }
        }
        Loader {
            active: page.manual && page.cardReady
            visible: active
            Layout.fillWidth: true
            onLoaded: page.reveal(this)
            sourceComponent: JoinForm {
                manual: true
                busy: page.busy !== ""
                error: page.manualError
                onSubmitted: (data) => page.join(data)
                onCanceled: page.manual = false
            }
        }
    }
}
