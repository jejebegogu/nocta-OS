// Passwortabfrage für Systemänderungen: kleines Glasfenster mit Schloss, Anlass (Text von
// polkit), Benutzer, Passwortfeld. Sichtbar nur, solange eine Anfrage offen ist.
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Nocta.Design

Window {
    id: win
    // Feste Größe, allein aus dem Inhalt abgeleitet. Grenzen nie an `height` binden: Das Fenster
    // hielt sich sonst auf seiner ersten Höhe fest (Qt 6.8 kennt die Inhaltshöhe vor dem Anzeigen
    // noch nicht, übrig blieben nur die Ränder und das Passwortfeld war abgeschnitten).
    readonly property int contentHeight: Math.ceil(col.implicitHeight + 2 * Theme.spacingXl)
    width: 440
    minimumWidth: 440; maximumWidth: 440
    onContentHeightChanged: fit()
    Component.onCompleted: fit()
    // Reihenfolge zählt: erst Platz machen, dann Höhe setzen, sonst kappt die alte Grenze die neue Höhe
    function fit() {
        const h = contentHeight
        maximumHeight = Math.max(h, height); minimumHeight = Math.min(h, height)
        height = h
        maximumHeight = h; minimumHeight = h
    }
    title: qsTr("Authentifizierung")
    color: "transparent"
    visible: agent.active
    onVisibleChanged: if (visible) { pw.text = ""; requestActivate(); pw.forceActiveFocus() }
    Connections {
        target: agent
        function onAsked() { win.requestActivate(); pw.forceActiveFocus() }
        function onChanged() {
            if (agent.error !== "" && !agent.busy) { pw.text = ""; pw.forceActiveFocus(); shake.restart() }
        }
    }
    Shortcut { sequence: "Escape"; onActivated: agent.cancel() }

    // Grober Klartext für technische Aktions-IDs, die polkit ohne eigene Meldung schickt
    function reason() { return agent.message !== "" ? agent.message : qsTr("Eine Anwendung möchte eine Systemänderung vornehmen.") }

    ColumnLayout {
        id: col
        x: Theme.spacingXl; y: Theme.spacingXl
        width: parent.width - 2 * Theme.spacingXl
        spacing: Theme.spacingMd
        transform: Translate { id: shakeX }
        SequentialAnimation { // Falsches Passwort: kurzes Kopfschütteln
            id: shake
            NumberAnimation { target: shakeX; property: "x"; to: -8; duration: 50 * Theme.motionFactor; easing.type: Easing.OutQuad }
            NumberAnimation { target: shakeX; property: "x"; to: 7; duration: 70 * Theme.motionFactor; easing.type: Easing.InOutQuad }
            NumberAnimation { target: shakeX; property: "x"; to: -4; duration: 60 * Theme.motionFactor; easing.type: Easing.InOutQuad }
            NumberAnimation { target: shakeX; property: "x"; to: 0; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
        }

        RowLayout {
            spacing: Theme.spacingMd
            Rectangle { // Schloss auf Akzent-Glasplatte
                width: 44; height: 44; radius: Theme.radiusMd
                color: Theme.colorAccentSubtle
                border.width: 1; border.color: Theme.colorEdgeLight
                Canvas {
                    anchors.centerIn: parent; width: 22; height: 22
                    onPaint: {
                        const c = getContext("2d"); c.reset();
                        c.strokeStyle = Theme.colorAccent; c.fillStyle = Theme.colorAccent; c.lineWidth = 2; c.lineCap = "round";
                        c.beginPath(); c.arc(11, 9, 5, Math.PI, 0); c.lineTo(16, 10); c.moveTo(6, 9); c.lineTo(6, 10); c.stroke();
                        c.beginPath(); c.roundedRect(3, 10, 16, 11, 3, 3); c.fill();
                    }
                }
            }
            ColumnLayout {
                spacing: 2
                Layout.fillWidth: true
                Text {
                    text: qsTr("Administratorrechte nötig"); color: Theme.colorTextPrimary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold
                }
                Text {
                    visible: !agent.plain // nur wenn der Anlass allein nicht reicht
                    text: agent.actionId; color: Theme.colorTextTertiary; elide: Text.ElideMiddle; Layout.fillWidth: true
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                }
            }
        }
        Text {
            text: win.reason(); color: Theme.colorTextSecondary; wrapMode: Text.Wrap; Layout.fillWidth: true
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        }
        Text {
            text: qsTr("Anmelden als ") + agent.user; color: Theme.colorTextSecondary; Layout.fillWidth: true; elide: Text.ElideRight
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.Medium
        }
        NTextField {
            id: pw
            Layout.fillWidth: true
            echoMode: TextInput.Password
            placeholderText: qsTr("Passwort")
            enabled: !agent.busy
            onAccepted: if (text !== "") agent.authenticate(text)
        }
        Text {
            // Platz bleibt immer reserviert, damit das Fenster nicht springen muss
            opacity: agent.error !== "" || agent.busy ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.durationHover } }
            text: agent.busy ? qsTr("Wird geprüft …") : agent.error
            color: agent.busy ? Theme.colorTextTertiary : Theme.colorDanger
            elide: Text.ElideRight; Layout.fillWidth: true
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
        }
        RowLayout {
            Layout.fillWidth: true; Layout.topMargin: Theme.spacingXs
            spacing: Theme.spacingSm
            Item { Layout.fillWidth: true }
            component Btn: Rectangle {
                id: b
                property string label
                property bool primary: false
                signal hit()
                implicitWidth: Math.max(104, t.implicitWidth + 32); implicitHeight: 34
                radius: Theme.radiusMd
                color: primary ? (m.pressed ? Theme.colorAccentPressed : m.containsMouse ? Theme.colorAccentHover : Theme.colorAccent)
                               : (m.pressed ? Theme.colorStatePressed : m.containsMouse ? Qt.rgba(1, 1, 1, 0.10) : Qt.rgba(1, 1, 1, 0.06))
                Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                border.width: 1; border.color: primary ? "transparent" : Theme.colorEdgeLightSoft
                opacity: enabled ? 1 : 0.5
                scale: m.pressed ? 0.96 : 1
                Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                Text {
                    id: t; anchors.centerIn: parent; text: b.label
                    color: b.primary ? Theme.colorTextOnAccent : Theme.colorTextPrimary
                    font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
                }
                MouseArea { id: m; anchors.fill: parent; hoverEnabled: true; onClicked: b.hit() }
            }
            Btn { label: qsTr("Abbrechen"); onHit: agent.cancel() }
            Btn { label: qsTr("Bestätigen"); primary: true; enabled: !agent.busy && pw.text !== ""; onHit: agent.authenticate(pw.text) }
        }
    }
}
