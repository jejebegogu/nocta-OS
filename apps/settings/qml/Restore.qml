// Seite „Wiederherstellung“: Wiederherstellungspunkte (Btrfs-Snapshots über nocta-snapshot,
// D-024) anzeigen, anlegen und das System auf einen davon zurücksetzen. Die Liste wird erst
// auf Knopfdruck geladen, weil dafür das Administrator-Passwort nötig ist.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    spacing: Theme.spacingLg
    property int confirmId: -1

    function kindLabel(s) {
        return s.kind === "pre" ? qsTr("vor einer Änderung") : s.kind === "post" ? qsTr("nach einer Änderung") : qsTr("manuell oder geplant")
    }
    // „2026-12-17 12:00:00“ (UTC laut snapper) → lokale Zeit „17.12.2026, 13:00“
    function when(d) {
        const t = new Date(d.replace(" ", "T") + "Z")
        return isNaN(t) ? d : t.toLocaleString(Qt.locale(), qsTr("dd.MM.yyyy, HH:mm"))
    }

    component Act: Rectangle {
        id: act
        property string text
        property bool danger: false
        property bool primary: false
        signal clicked()
        implicitWidth: t.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 30; radius: Theme.radiusMd
        opacity: enabled ? 1 : 0.45
        color: danger ? (m.containsMouse ? Qt.lighter(Theme.colorDanger, 1.08) : Theme.colorDanger)
             : primary ? (m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
             : (m.pressed ? Theme.colorStatePressed : m.containsMouse ? Qt.rgba(1, 1, 1, 0.12) : Qt.rgba(1, 1, 1, 0.07))
        border.width: danger || primary ? 0 : 1; border.color: Theme.colorEdgeLightSoft
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Text {
            id: t; anchors.centerIn: parent; text: act.text
            color: act.danger ? Theme.colorTextOnDanger : act.primary ? Theme.colorTextOnAccent : Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
        }
        MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; enabled: act.enabled; cursorShape: Qt.PointingHandCursor; onClicked: act.clicked() }
    }

    Text {
        Layout.fillWidth: true; wrapMode: Text.Wrap; lineHeight: 1.25
        text: qsTr("Ein Wiederherstellungspunkt hält den Zustand des Systems fest: Programme, Einstellungen unter /etc, Treiber. Persönliche Dateien in /home bleiben beim Zurücksetzen unverändert. Vor dem Zurücksetzen wird der aktuelle Stand selbst gesichert, du kannst also wieder zurück.")
        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    // Nach erfolgreichem Zurücksetzen
    Rectangle {
        visible: snapshots.rebootRequired
        Layout.fillWidth: true; radius: Theme.radiusLg
        implicitHeight: rb.implicitHeight + 2 * Theme.spacingLg
        color: Qt.rgba(0.16, 0.62, 0.56, 0.16); border.width: 1; border.color: Theme.colorAccent
        RowLayout {
            id: rb; x: Theme.spacingLg; y: Theme.spacingLg; width: parent.width - 2 * Theme.spacingLg; spacing: Theme.spacingLg
            Text {
                Layout.fillWidth: true; wrapMode: Text.Wrap
                text: qsTr("Zurückgesetzt. Der gewählte Stand gilt ab dem nächsten Start.")
                color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
            }
            Act { primary: true; text: qsTr("Jetzt neu starten"); onClicked: snapshots.reboot() }
        }
    }

    Text {
        visible: snapshots.error !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: snapshots.error
        color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    // Noch nicht geladen
    NGroup {
        visible: !snapshots.loaded
        Layout.fillWidth: true
        NRow {
            title: qsTr("Wiederherstellungspunkte"); divider: false
            subtitle: snapshots.busy === "list" ? qsTr("Wird geladen …") : qsTr("Zum Anzeigen ist das Administrator-Passwort nötig.")
            Act { text: qsTr("Anzeigen"); enabled: snapshots.busy === ""; onClicked: snapshots.refresh() }
        }
    }

    NGroup {
        visible: snapshots.loaded
        Layout.fillWidth: true
        title: qsTr("Neuer Wiederherstellungspunkt")
        NRow {
            title: qsTr("Beschreibung"); divider: false
            subtitle: snapshots.busy === "create" ? qsTr("Wird angelegt …") : qsTr("Zum Beispiel „Vor dem Grafiktreiber“.")
            Row {
                spacing: Theme.spacingSm
                NTextField { id: desc; implicitWidth: 240; placeholderText: qsTr("Beschreibung") }
                Act {
                    text: qsTr("Anlegen"); enabled: snapshots.busy === "" && desc.text.trim() !== ""
                    onClicked: { snapshots.create(desc.text.trim()); desc.text = "" }
                }
            }
        }
    }

    NGroup {
        visible: snapshots.loaded
        Layout.fillWidth: true
        title: qsTr("Vorhandene Wiederherstellungspunkte")
        NRow {
            visible: snapshots.list.length === 0
            title: qsTr("Noch keine"); divider: false
            subtitle: qsTr("Nocta legt bei Updates über die Software-App automatisch einen an.")
        }
        Repeater {
            model: snapshots.list
            delegate: NRow {
                id: row
                required property var modelData
                required property int index
                readonly property bool asking: page.confirmId === modelData.id
                title: asking ? qsTr("Auf diesen Stand zurücksetzen?") : (modelData.description || qsTr("Ohne Beschreibung"))
                subtitle: asking ? qsTr("„") + (modelData.description || qsTr("Nr. ") + modelData.id) + qsTr("“ vom ") + page.when(modelData.date) + qsTr(". Danach ist ein Neustart nötig.")
                                 : page.when(modelData.date) + " · " + page.kindLabel(modelData) + qsTr(" · Nr. ") + modelData.id
                divider: index < snapshots.list.length - 1
                Row {
                    spacing: Theme.spacingSm
                    Act { visible: !row.asking; text: qsTr("Zurücksetzen …"); enabled: snapshots.busy === ""; onClicked: page.confirmId = row.modelData.id }
                    Act { visible: row.asking; text: qsTr("Abbrechen"); onClicked: page.confirmId = -1 }
                    Act {
                        visible: row.asking; danger: true
                        text: snapshots.busy === "restore" ? qsTr("Wird zurückgesetzt …") : qsTr("Zurücksetzen")
                        enabled: snapshots.busy === ""
                        onClicked: { snapshots.restore(row.modelData.id); page.confirmId = -1 }
                    }
                }
            }
        }
    }
}
