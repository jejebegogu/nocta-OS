// Angaben zu einem WLAN (D-183): Verbindung, Adressen, Lease; Passwort und QR-Code erst auf Knopfdruck,
// NAT-Typ nur auf Knopfdruck, weil er zwei Server im Internet fragt. Daten aus `nocta-ctl wifi info`.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: box
    property string ssid: ""
    property var info: null
    property var secret: null         // {password, qr}, nur solange aufgedeckt
    property var nat: null
    property bool asking: false       // NAT-Abfrage läuft
    property string problem: ""
    signal forgot()
    spacing: 0

    function refresh() { ctl.runAsync("winfo:" + ssid, ["wifi", "info", ssid]) }
    Component.onCompleted: refresh()
    Timer { interval: 5000; repeat: true; running: true; onTriggered: box.refresh() }
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "winfo:" + box.ssid) {
                if (r.rows !== undefined && JSON.stringify(r) !== JSON.stringify(box.info)) box.info = r;
            } else if (tag === "wsecret:" + box.ssid) {
                box.problem = r.ok ? "" : (r.error || qsTr("Das Passwort ist nicht lesbar."));
                box.secret = r.ok ? r : null;
            } else if (tag === "wnat:" + box.ssid) {
                box.asking = false;
                box.nat = r;
            } else if (tag === "wauto:" + box.ssid) {
                box.problem = r.ok ? "" : (r.message || r.error);
                box.info = null;  // Schalter zeigt wieder, was wirklich gilt
                box.refresh();
            }
        }
    }

    NRow {
        visible: !!box.info && box.info.known
        title: qsTr("Automatisch verbinden")
        subtitle: qsTr("Nocta verbindet sich von selbst mit diesem Netz, sobald es in Reichweite ist.")
        NSwitch {
            checked: !!box.info && box.info.autoconnect
            onToggled: ctl.runAsync("wauto:" + box.ssid, ["wifi", "auto", box.ssid, checked ? "on" : "off"])
        }
    }
    GridLayout {
        Layout.fillWidth: true
        Layout.margins: Theme.spacingLg
        columns: 2
        columnSpacing: Theme.spacingLg; rowSpacing: 8
        Repeater {
            // Titel und Wert abwechselnd, damit beide Spalten ausgerichtet sind
            model: {
                if (!box.info) return [{ text: qsTr("Wird abgefragt …"), value: false }];
                const cells = [];
                for (let i = 0; i < box.info.rows.length; i++)
                    cells.push({ text: box.info.rows[i].title, value: false }, { text: box.info.rows[i].value, value: true });
                return cells;
            }
            delegate: TextEdit {
                required property var modelData
                Layout.fillWidth: modelData.value
                Layout.alignment: Qt.AlignTop
                readOnly: true
                selectByMouse: modelData.value
                text: modelData.text
                wrapMode: modelData.value ? TextEdit.Wrap : TextEdit.NoWrap
                color: modelData.value ? Theme.colorTextPrimary : Theme.colorTextTertiary
                selectionColor: Theme.colorAccent
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
            }
        }
    }
    NRow {
        visible: !!box.info && box.info.active
        title: qsTr("NAT-Typ")
        subtitle: box.asking ? qsTr("Wird geprüft …")
            : box.nat ? (box.nat.text || box.nat.error) + (box.nat.address ? "\n" + qsTr("Öffentliche IPv4-Adresse: ") + box.nat.address : "")
            : qsTr("Wichtig für Spiele und Anrufe. Die Prüfung fragt je einen Server von Google und Cloudflare.")
        TextButton {
            text: qsTr("Prüfen")
            enabled: !box.asking
            onClicked: { box.asking = true; ctl.runAsync("wnat:" + box.ssid, ["wifi", "nat"]) }
        }
    }
    NRow {
        visible: !!box.info && box.info.known && (box.info.secret || box.info.shareable)
        title: !!box.info && box.info.secret ? qsTr("Passwort") : qsTr("Netz teilen")
        subtitle: box.problem !== "" ? box.problem
            : box.secret ? (box.secret.password || qsTr("Dieses Netz hat kein Passwort."))
            : box.info && box.info.secret ? "••••••••" : qsTr("QR-Code zum Verbinden mit dem Handy")
        divider: !box.secret
        TextButton {
            text: box.secret ? qsTr("Verbergen") : qsTr("Anzeigen")
            onClicked: { if (box.secret) box.secret = null; else ctl.runAsync("wsecret:" + box.ssid, ["wifi", "secret", box.ssid]) }
        }
    }
    // QR-Code: dunkel auf hell mit vier Feldern Rand, sonst lesen ihn manche Kameras nicht
    RowLayout {
        visible: !!box.secret && box.secret.qr.length > 0
        Layout.fillWidth: true
        Layout.leftMargin: Theme.spacingLg; Layout.rightMargin: Theme.spacingLg; Layout.bottomMargin: Theme.spacingLg
        spacing: Theme.spacingLg
        Canvas {
            id: code
            readonly property var rows: box.secret ? box.secret.qr : []
            readonly property int cell: 5
            implicitWidth: (rows.length + 8) * cell; implicitHeight: implicitWidth
            onRowsChanged: requestPaint()
            onWidthChanged: requestPaint()
            onPaint: {
                const g = getContext("2d");
                g.reset();
                g.fillStyle = "white"; g.fillRect(0, 0, width, height);
                g.fillStyle = "black";
                for (let y = 0; y < rows.length; y++)
                    for (let x = 0; x < rows.length; x++)
                        if (rows[y][x] === "1") g.fillRect((x + 4) * cell, (y + 4) * cell, cell, cell);
            }
        }
        Text {
            Layout.fillWidth: true
            text: qsTr("Mit der Handykamera scannen, dann verbindet sich das Handy. Der Code enthält das Passwort, zeig ihn also nicht jedem.")
            wrapMode: Text.Wrap; color: Theme.colorTextTertiary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
        }
    }
    NRow {
        visible: !!box.info && box.info.known
        title: qsTr("Netz vergessen")
        subtitle: qsTr("Löscht Passwort und Einstellungen dieses Netzes.")
        TextButton { text: qsTr("Vergessen"); danger: true; onClicked: box.forgot() }
    }
}
