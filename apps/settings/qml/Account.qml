// Konto: angezeigter Name und Passwort ändern (D-082). Über `nocta-ctl account …`, das die
// Systemprogramme chfn und passwd nutzt; Passwörter gehen über stdin, nie als Argument.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

NGroup {
    id: acc
    title: qsTr("Konto")
    property bool active: false
    property var info: null
    property string busy: ""        // "name" oder "password" während einer Änderung
    property string message: ""
    property bool failed: false
    property string open: ""        // aufgeklappter Bereich: "name" oder "password"
    function refresh() { ctl.runAsync("account", ["account"]) }
    onActiveChanged: if (active) refresh()
    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "account") { acc.info = r && r.ok ? r : null; return; }
            if (tag !== "account-name" && tag !== "account-password") return;
            acc.busy = "";
            acc.failed = !(r && r.ok);
            acc.message = acc.failed ? ((r && r.error) || qsTr("Nicht geändert"))
                : tag === "account-name" ? qsTr("Name geändert.") : qsTr("Passwort geändert.");
            if (!acc.failed) {
                acc.open = "";
                nameCur.text = ""; pwCur.text = ""; pwNew.text = ""; pwRep.text = "";
                acc.refresh();
            }
        }
    }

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

    NRow {
        title: acc.info ? (acc.info.name || acc.info.user) : qsTr("Konto")
        subtitle: acc.info ? qsTr("Benutzername ") + acc.info.user : ""
        Act { text: qsTr("Name ändern"); onClicked: { acc.open = acc.open === "name" ? "" : "name"; acc.message = ""; newName.text = acc.info ? acc.info.name : "" } }
    }
    ColumnLayout {
        visible: acc.open === "name"
        Layout.fillWidth: true
        Layout.leftMargin: 16; Layout.rightMargin: 16; Layout.bottomMargin: 12
        spacing: 8
        NTextField { id: newName; Layout.fillWidth: true; placeholderText: qsTr("Angezeigter Name") }
        RowLayout {
            spacing: 10
            NTextField { id: nameCur; Layout.fillWidth: true; echoMode: TextInput.Password; placeholderText: qsTr("Aktuelles Passwort zur Bestätigung")
                onAccepted: saveName.clicked() }
            Act {
                id: saveName
                primary: true
                text: acc.busy === "name" ? qsTr("Speichert …") : qsTr("Speichern")
                enabled: newName.text.trim().length > 0 && nameCur.text.length > 0 && acc.busy === ""
                onClicked: { acc.busy = "name"; ctl.runAsync("account-name", ["account", "name", newName.text.trim()], nameCur.text + "\n") }
            }
        }
    }
    NRow {
        title: qsTr("Passwort")
        subtitle: qsTr("Gilt für Anmeldung, Sperrbildschirm und Systemänderungen.")
        divider: acc.open === "password" || acc.message !== ""
        Act { text: qsTr("Passwort ändern"); onClicked: { acc.open = acc.open === "password" ? "" : "password"; acc.message = "" } }
    }
    ColumnLayout {
        visible: acc.open === "password"
        Layout.fillWidth: true
        Layout.leftMargin: 16; Layout.rightMargin: 16; Layout.bottomMargin: 12
        spacing: 8
        NTextField { id: pwCur; Layout.fillWidth: true; echoMode: TextInput.Password; placeholderText: qsTr("Aktuelles Passwort") }
        NTextField { id: pwNew; Layout.fillWidth: true; echoMode: TextInput.Password; placeholderText: qsTr("Neues Passwort") }
        RowLayout {
            spacing: 10
            NTextField { id: pwRep; Layout.fillWidth: true; echoMode: TextInput.Password; placeholderText: qsTr("Neues Passwort wiederholen")
                onAccepted: if (savePw.enabled) savePw.clicked() }
            Act {
                id: savePw
                primary: true
                text: acc.busy === "password" ? qsTr("Ändert …") : qsTr("Ändern")
                enabled: pwCur.text.length > 0 && pwNew.text.length > 0 && pwNew.text === pwRep.text && acc.busy === ""
                onClicked: { acc.busy = "password"; ctl.runAsync("account-password", ["account", "password"], pwCur.text + "\n" + pwNew.text + "\n") }
            }
        }
        Text {
            visible: pwRep.text.length > 0 && pwNew.text !== pwRep.text
            text: qsTr("Die neuen Passwörter stimmen nicht überein.")
            color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
        }
    }
    NRow {
        visible: acc.message !== ""
        divider: false
        title: acc.message
    }
}
