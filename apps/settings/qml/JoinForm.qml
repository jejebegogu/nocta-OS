// WLAN-Formular (D-148): Netz von Hand (SSID, Sicherheit) oder Anmeldung mit Benutzername und
// Passwort an einem Schul-, Uni- oder Firmennetz (WPA-Enterprise, 802.1X). Schickt nur Angaben ab,
// verbinden macht die Seite (Network.qml).
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: form
    property bool manual: false       // SSID und Sicherheit selbst wählen
    property string ssid: ""
    property string security: manual ? "personal" : "enterprise"
    property string method: "peap"
    property bool more: false
    property bool busy: false
    property string error: ""
    signal submitted(var data)
    signal canceled()
    readonly property bool enterprise: security === "enterprise"
    readonly property bool complete: (manual ? name.text !== "" : ssid !== "")
        && (security === "open" || (enterprise ? user.text.trim() !== "" && pw.text !== "" : pw.text.length >= 8))
    spacing: 10

    function submit() {
        if (!complete || busy) return;
        submitted({
            ssid: manual ? name.text : ssid, hidden: manual, security: security,
            password: security === "open" ? "" : pw.text,
            user: enterprise ? user.text : "", method: method,
            anonymous: enterprise ? anonymous.text : "", domain: enterprise ? domain.text : "", ca_file: enterprise ? ca.text : ""
        });
    }
    Component.onCompleted: (manual ? name : user).forceActiveFocus()

    component Label: Text {
        color: Theme.colorTextSecondary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        Layout.preferredWidth: 130
    }

    GridLayout {
        columns: 2
        columnSpacing: 12; rowSpacing: 8
        Layout.fillWidth: true
        Layout.topMargin: 10; Layout.leftMargin: Theme.spacingLg; Layout.rightMargin: Theme.spacingLg

        Label { visible: form.manual; text: qsTr("Name (SSID)") }
        NTextField {
            id: name
            visible: form.manual
            Layout.fillWidth: true
            placeholderText: qsTr("Genau wie beim Router, auch groß und klein")
            onAccepted: form.submit()
        }
        Label { visible: form.manual; text: qsTr("Sicherheit") }
        NSelect {
            visible: form.manual
            Layout.fillWidth: true
            model: [
                { value: "personal", label: qsTr("Passwort (WPA2/WPA3)") },
                { value: "enterprise", label: qsTr("Benutzername und Passwort (Schule, Uni, Firma)") },
                { value: "open", label: qsTr("Ohne Passwort") }
            ]
            current: form.security
            onPicked: (v) => form.security = v
        }
        Label { visible: form.enterprise; text: qsTr("Benutzername") }
        NTextField {
            id: user
            visible: form.enterprise
            Layout.fillWidth: true
            placeholderText: qsTr("Dein Konto dort, oft wie eine E-Mail-Adresse")
            onAccepted: form.submit()
        }
        Label { visible: form.security !== "open"; text: qsTr("Passwort") }
        RowLayout {
            visible: form.security !== "open"
            Layout.fillWidth: true
            spacing: 10
            NTextField {
                id: pw
                Layout.fillWidth: true
                echoMode: show.checked ? TextInput.Normal : TextInput.Password
                placeholderText: form.enterprise ? "" : qsTr("Mindestens 8 Zeichen")
                onAccepted: form.submit()
            }
            NSwitch { id: show; Accessible.name: qsTr("Passwort anzeigen") }
            Text { text: qsTr("Anzeigen"); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption }
        }
        Label { visible: form.enterprise && form.more; text: qsTr("Anmeldeart") }
        NSelect {
            visible: form.enterprise && form.more
            Layout.fillWidth: true
            model: [{ value: "peap", label: qsTr("PEAP mit MSCHAPv2 (üblich)") }, { value: "ttls", label: qsTr("TTLS mit PAP") }]
            current: form.method
            onPicked: (v) => form.method = v
        }
        Label { visible: form.enterprise && form.more; text: qsTr("Anmeldeserver") }
        NTextField {
            id: domain
            visible: form.enterprise && form.more
            Layout.fillWidth: true
            placeholderText: qsTr("z. B. radius.schule.de")
            onAccepted: form.submit()
        }
        Label { visible: form.enterprise && form.more; text: qsTr("Zertifikat") }
        NTextField {
            id: ca
            visible: form.enterprise && form.more
            Layout.fillWidth: true
            placeholderText: qsTr("Dateipfad, leer = Zertifikate des Systems")
            onAccepted: form.submit()
        }
        Label { visible: form.enterprise && form.more; text: qsTr("Äußere Kennung") }
        NTextField {
            id: anonymous
            visible: form.enterprise && form.more
            Layout.fillWidth: true
            placeholderText: qsTr("z. B. anonymous@schule.de, leer = Benutzername")
            onAccepted: form.submit()
        }
    }
    Text {
        visible: text !== ""
        Layout.fillWidth: true
        Layout.leftMargin: Theme.spacingLg; Layout.rightMargin: Theme.spacingLg
        wrapMode: Text.Wrap
        text: form.error !== "" ? form.error
            : form.enterprise && domain.text.trim() === "" && ca.text.trim() === ""
              ? qsTr("Ohne Anmeldeserver prüft Nocta nicht, ob das Netz echt ist. Kennst du seinen Namen (steht oft in der WLAN-Anleitung der Schule), trag ihn unter „Mehr“ ein.")
              : ""
        color: form.error !== "" ? Theme.colorDanger : Theme.colorTextTertiary
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
    }
    RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: Theme.spacingLg; Layout.rightMargin: Theme.spacingLg; Layout.bottomMargin: 12
        spacing: 10
        TextButton { visible: form.enterprise; text: form.more ? qsTr("Weniger") : qsTr("Mehr"); onClicked: form.more = !form.more }
        Item { Layout.fillWidth: true }
        TextButton { text: qsTr("Abbrechen"); onClicked: form.canceled() }
        TextButton {
            primary: true
            text: form.busy ? qsTr("Verbinde …") : qsTr("Verbinden")
            enabled: form.complete && !form.busy
            onClicked: form.submit()
        }
    }
}
