// Willkommen (D-083): kurzer Rundgang beim ersten Anmelden, wie bei Mint/Ubuntu/Fedora.
// Nur Schritte mit echter Wirkung: Bildschirm und Apps öffnen die richtigen Programme, Updates
// schaltet die echte Einstellung, die Tastenkürzel sind die des Compositors (input.rs).
// „Fertig“ legt ~/.config/nocta/welcome-done an; danach startet nocta-welcome nicht mehr von selbst.
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Nocta.Design

Window {
    id: win
    width: 760; height: 540
    minimumWidth: 640; minimumHeight: 480
    visible: true
    title: qsTr("Willkommen")
    color: "transparent"

    property int step: 0
    readonly property int steps: 5
    readonly property var st: ctl.state

    function finish() {
        ctl.runAsync("welcome-done", ["welcome", "done"]);
    }
    Connections {
        target: ctl
        function onDone(tag, r) { if (tag === "welcome-done") Qt.quit() }
    }
    Shortcut { sequence: "Escape"; onActivated: Qt.quit() }
    Shortcut { sequence: "Right"; onActivated: win.step = Math.min(win.step + 1, win.steps - 1) }
    Shortcut { sequence: "Left"; onActivated: win.step = Math.max(win.step - 1, 0) }

    component Act: Rectangle {
        id: act
        property string text
        property bool primary: false
        signal clicked()
        implicitWidth: t.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 34; radius: Theme.radiusMd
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
    component Heading: Text {
        color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: 28; font.weight: Font.DemiBold
        Layout.fillWidth: true; wrapMode: Text.Wrap
    }
    component Body: Text {
        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        Layout.fillWidth: true; wrapMode: Text.Wrap; lineHeight: 1.25
    }
    component Key: Rectangle {
        property string k
        implicitWidth: kt.implicitWidth + 16; implicitHeight: 26; radius: Theme.radiusSm
        color: Qt.rgba(1, 1, 1, 0.08); border.width: 1; border.color: Theme.colorEdgeLightSoft
        Text { id: kt; anchors.centerIn: parent; text: parent.k; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption; font.weight: Font.DemiBold }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Theme.spacingXl
        spacing: Theme.spacingLg

        // Seiten mit weichem Überblenden und leichtem Gleiten
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            Repeater {
                model: win.steps
                Item {
                    id: pageItem
                    required property int index
                    anchors.fill: parent
                    readonly property bool cur: win.step === index
                    opacity: cur ? 1 : 0
                    visible: opacity > 0.01
                    transform: Translate { x: pageItem.cur ? 0 : (pageItem.index < win.step ? -40 : 40)
                        Behavior on x { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } } }
                    Behavior on opacity { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Loader { anchors.fill: parent; sourceComponent: [hello, screen, apps, updates, keys][pageItem.index] }
                }
            }
        }

        // Punkte und Knöpfe
        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spacingMd
            Row {
                spacing: 8
                Repeater {
                    model: win.steps
                    Rectangle {
                        required property int index
                        width: index === win.step ? 22 : 8; height: 8; radius: 4
                        color: index === win.step ? Theme.colorAccent : Qt.rgba(1, 1, 1, 0.22)
                        Behavior on width { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                        MouseArea { anchors.fill: parent; anchors.margins: -6; cursorShape: Qt.PointingHandCursor; onClicked: win.step = parent.index }
                    }
                }
            }
            Item { Layout.fillWidth: true }
            Act { visible: win.step > 0; text: qsTr("Zurück"); onClicked: win.step-- }
            Act {
                primary: true
                text: win.step === win.steps - 1 ? qsTr("Los geht’s") : qsTr("Weiter")
                onClicked: win.step === win.steps - 1 ? win.finish() : win.step++
            }
        }
    }

    Component {
        id: hello
        ColumnLayout {
            spacing: Theme.spacingMd
            Item { Layout.fillHeight: true }
            Text { text: "✦"; color: Theme.colorAccent; font.pixelSize: 44 }
            Heading { text: qsTr("Willkommen bei Nocta") }
            Body { text: qsTr("Ein paar Dinge zum Einrichten, dauert keine Minute. Alles hier findest du später auch in den Einstellungen; diesen Rundgang öffnet „Erste Schritte“ im Starter erneut.") }
            Item { Layout.fillHeight: true }
        }
    }
    Component {
        id: screen
        ColumnLayout {
            spacing: Theme.spacingMd
            Item { Layout.fillHeight: true }
            Heading { text: qsTr("Dein Bildschirm") }
            Body { text: qsTr("Nocta nimmt beim Start die höchste Bildrate, die dein Monitor kann. Auflösung, Größe von Schrift und Fenstern (Zoom), Nachtlicht und weitere Bildschirme stellst du unter Anzeige ein. Auf einem breiten Monitor rasten Fenster mit Super+← oder Super+→ mehrfach in Hälften, Dritteln und zwei Dritteln ein.") }
            Act { text: qsTr("Anzeige öffnen"); onClicked: ctl.launchWith("nocta-settings", ["--page", qsTr("Anzeige")]) }
            Item { Layout.fillHeight: true }
        }
    }
    Component {
        id: apps
        ColumnLayout {
            spacing: Theme.spacingMd
            Item { Layout.fillHeight: true }
            Heading { text: qsTr("Apps holen") }
            Body { text: qsTr("Im App-Center findest du Steam, Discord, Spotify, Claude, ChatGPT, Obsidian, WhatsApp und Tausende weitere Apps aus Debian und Flathub. Viele Windows-Programme lassen sich dort ebenfalls installieren. Welche App Links, Bilder, Videos oder PDFs öffnet und was beim Anmelden startet, legst du unter Einstellungen → Apps fest.") }
            RowLayout {
                spacing: Theme.spacingMd
                Act { primary: true; text: qsTr("App-Center öffnen"); onClicked: ctl.launch("nocta-store") }
                Act { text: qsTr("Standard-Apps"); onClicked: ctl.launchWith("nocta-settings", ["--page", qsTr("Apps")]) }
            }
            Item { Layout.fillHeight: true }
        }
    }
    Component {
        id: updates
        ColumnLayout {
            spacing: Theme.spacingMd
            Item { Layout.fillHeight: true }
            Heading { text: qsTr("Updates und Sicherheit") }
            Body { text: qsTr("Sicherheitsupdates installiert Nocta von selbst. Vor jedem größeren Update entsteht ein Schnappschuss, zu dem du unter Wiederherstellung zurückkehren kannst, falls etwas nicht mehr läuft.") }
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacingMd
                Body { text: qsTr("Mitteilung, wenn weitere Updates bereitliegen"); color: Theme.colorTextPrimary }
                NSwitch { checked: win.st.update_check !== false; onToggled: ctl.set("update_check", checked ? "on" : "off") }
            }
            Item { Layout.fillHeight: true }
        }
    }
    Component {
        id: keys
        ColumnLayout {
            spacing: Theme.spacingSm
            Heading { text: qsTr("Die wichtigsten Tastenkürzel") }
            Body { text: qsTr("Super ist die Windows-Taste."); Layout.bottomMargin: Theme.spacingSm }
            GridLayout {
                columns: 2
                columnSpacing: Theme.spacingLg; rowSpacing: 10
                Layout.fillWidth: true
                Repeater {
                    model: [
                        [[qsTr("Super")], qsTr("Startmenü öffnen, einfach lostippen sucht")],
                        [[qsTr("Alt"), qsTr("Tab")], qsTr("Zwischen Fenstern wechseln, mit Vorschau")],
                        [[qsTr("Super"), "← → ↑ ↓"], qsTr("Fenster einrasten, maximieren, minimieren")],
                        [[qsTr("Super"), "E"], qsTr("Dateien")],
                        [[qsTr("Super"), "D"], qsTr("Schreibtisch zeigen")],
                        [[qsTr("Super"), "V"], qsTr("Zwischenablage-Verlauf")],
                        [[qsTr("Super"), "."], qsTr("Emoji")],
                        [[qsTr("Super"), qsTr("Umschalt"), "S"], qsTr("Bildschirmfoto eines Bereichs")],
                        [[qsTr("Super"), "L"], qsTr("Sperren")],
                        [[qsTr("Super"), "Q"], qsTr("Fenster schließen")]
                    ]
                    delegate: RowLayout {
                        required property var modelData
                        Layout.columnSpan: 1
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater { model: parent.modelData[0]; Key { required property string modelData; k: modelData } }
                        Text {
                            Layout.leftMargin: 6; Layout.fillWidth: true
                            text: parent.modelData[1]; elide: Text.ElideRight
                            color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                        }
                    }
                }
            }
            Item { Layout.fillHeight: true }
        }
    }
}
