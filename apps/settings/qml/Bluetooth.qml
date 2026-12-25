// Bluetooth (D-148): an/aus, gekoppelte Geräte, Geräte in der Nähe suchen und koppeln, auch mit
// Code zum Vergleichen oder Eintippen. Daten aus `nocta-ctl bluetooth` (BlueZ).
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var bt: null
    property bool switching: false    // an/aus läuft noch
    property bool scanning: false
    property string switchError: ""
    property string busy: ""          // Adresse, mit der gerade etwas passiert
    property string busyText: ""
    property var question: null       // {event: "confirm" | "type", code}
    property var notes: ({})          // Adresse → Meldung
    readonly property bool on: !!bt && bt.enabled
    readonly property var mine: on ? bt.devices.filter(d => d.paired) : []
    readonly property var near: on ? bt.devices.filter(d => !d.paired) : []
    spacing: 16

    function refresh() { ctl.runAsync("bt", ["bluetooth"]) }
    function scan() {
        if (scanning || !on) return;
        scanning = true;
        ctl.runAsync("bt-scan", ["bluetooth", "scan"]);
    }
    function note(address, text) {
        const n = Object.assign({}, notes);
        if (text) n[address] = text; else delete n[address];
        notes = n;
    }
    function act(verb, address, text) {
        busy = address; busyText = text; question = null;
        note(address, "");
        if (verb === "pair") ctl.converse("bt-act:" + address, ["bluetooth", verb, address]);
        else ctl.runAsync("bt-act:" + address, ["bluetooth", verb, address]);
    }
    function answer(yes) {
        ctl.answer("bt-act:" + busy, yes ? "yes" : "no");
        question = null;
    }
    // Von selbst suchen, sobald die Seite offen und Bluetooth an ist
    onActiveChanged: if (active) { refresh(); scan() }
    onOnChanged: if (on && active) scan()
    Timer { interval: 2000; repeat: true; running: page.active; onTriggered: page.refresh() }
    Connections {
        target: ctl
        function onAsked(tag, what) { if (tag === "bt-act:" + page.busy) page.question = what }
        function onDone(tag, r) {
            if (tag === "bt" || tag === "bt-scan") {
                if (tag === "bt-scan") page.scanning = false;
                const next = r && r.devices !== undefined ? r : null;
                // Nur bei Änderungen neu bauen, sonst verlöre ein Knopf mitten im Klick seine Zeile
                if (JSON.stringify(next) !== JSON.stringify(page.bt)) page.bt = next;
            } else if (tag === "bt-power") {
                page.switching = false;
                page.switchError = r.ok ? "" : (r.message || r.error || "Umschalten fehlgeschlagen");
                page.refresh();
            } else if (tag.startsWith("bt-act:")) {
                const address = tag.slice(7);
                if (!r.ok) page.note(address, r.message || r.error);
                page.busy = ""; page.question = null;
                page.refresh();
            }
        }
    }
    function kind(icon) {
        const names = { "audio-headphones": "Kopfhörer", "audio-headset": "Headset", "audio-card": "Lautsprecher", "input-mouse": "Maus",
            "input-keyboard": "Tastatur", "input-gaming": "Controller", "input-tablet": "Stift oder Tablet", "phone": "Handy",
            "computer": "Computer", "camera-photo": "Kamera", "printer": "Drucker", "video-display": "Fernseher" };
        return names[icon] || "Gerät";
    }

    component DeviceRow: ColumnLayout {
        id: row
        required property var modelData
        required property int index
        property int count: 0
        readonly property bool isBusy: page.busy === modelData.address
        readonly property bool asks: isBusy && !!page.question
        Layout.fillWidth: true
        spacing: 0
        NRow {
            Layout.fillWidth: true
            title: row.modelData.name
            subtitle: {
                if (row.isBusy) return page.busyText;
                if (page.notes[row.modelData.address]) return page.notes[row.modelData.address];
                const parts = [page.kind(row.modelData.icon)];
                if (row.modelData.connected) parts.push("verbunden");
                if (typeof row.modelData.battery === "number") parts.push("Akku " + row.modelData.battery + " %");
                return parts.join(" · ");
            }
            divider: !row.asks && row.index < row.count - 1
            RowLayout {
                spacing: 10
                TextButton {
                    visible: row.modelData.paired
                    enabled: page.busy === ""
                    text: "Entfernen"
                    onClicked: page.act("forget", row.modelData.address, "Wird entfernt …")
                }
                TextButton {
                    enabled: page.busy === ""
                    primary: !row.modelData.connected
                    text: !row.modelData.paired ? "Koppeln" : row.modelData.connected ? "Trennen" : "Verbinden"
                    onClicked: {
                        const a = row.modelData.address;
                        if (!row.modelData.paired) page.act("pair", a, "Kopple …");
                        else if (row.modelData.connected) page.act("disconnect", a, "Trenne …");
                        else page.act("connect", a, "Verbinde …");
                    }
                }
            }
        }
        // Code vergleichen (Handy) oder auf dem Gerät eintippen (Tastatur)
        RowLayout {
            visible: row.asks
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spacingLg; Layout.rightMargin: Theme.spacingLg; Layout.bottomMargin: 12
            spacing: 12
            Text {
                text: page.question ? page.question.code : ""
                color: Theme.colorAccent
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold; font.letterSpacing: 3
            }
            Text {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: page.question && page.question.event === "type"
                    ? "Tippe diesen Code auf dem Gerät und drücke dort die Eingabetaste."
                    : "Zeigt das andere Gerät denselben Code?"
                color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            }
            TextButton { visible: !!page.question && page.question.event === "confirm"; text: "Nein"; onClicked: page.answer(false) }
            TextButton { visible: !!page.question && page.question.event === "confirm"; primary: true; text: "Ja, koppeln"; onClicked: page.answer(true) }
        }
    }

    NGroup {
        Layout.fillWidth: true
        NRow {
            title: "Bluetooth"
            subtitle: !page.bt ? "Wird abgefragt …" : !page.bt.present ? "Kein Bluetooth-Adapter erkannt"
                : page.switching ? "Wird umgeschaltet …" : page.switchError !== "" ? page.switchError
                : page.on ? "Eingeschaltet" : "Ausgeschaltet"
            divider: false
            NSwitch {
                enabled: !!page.bt && page.bt.present && !page.switching
                checked: page.on
                onToggled: { page.switching = true; ctl.runAsync("bt-power", ["bluetooth", checked ? "on" : "off"]) }
            }
        }
    }
    NGroup {
        title: "Meine Geräte"
        visible: page.mine.length > 0
        Layout.fillWidth: true
        Repeater { model: page.mine; delegate: DeviceRow { count: page.mine.length } }
    }
    NGroup {
        title: "In der Nähe"
        visible: page.on
        Layout.fillWidth: true
        NRow {
            title: "Neues Gerät"
            subtitle: page.scanning ? "Suche läuft. Schalte am Gerät den Kopplungsmodus ein."
                : page.near.length === 0 ? "Nichts gefunden. Ist das Gerät im Kopplungsmodus?" : "Nicht dabei? Kopplungsmodus einschalten und neu suchen."
            divider: page.near.length > 0
            TextButton {
                text: page.scanning ? "Sucht …" : "Neu suchen"
                enabled: !page.scanning && page.busy === ""
                onClicked: page.scan()
            }
        }
        Repeater { model: page.near; delegate: DeviceRow { count: page.near.length } }
    }
}
