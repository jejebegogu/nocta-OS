// Zuschauerfenster der Bau-VM (D-218): oben Auftrag und Schritt, darunter die laufende Ausgabe und beim Probestart
// das Bild des Test-Nocta. Nur zum Gucken, Eingaben gibt es nicht.
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Nocta.Design

Window {
    id: win
    width: 1080; height: 660
    minimumWidth: 560; minimumHeight: 400
    visible: true
    title: qsTr("Nocta-Bau: Zuschauerfenster")
    color: "transparent"

    property double now: Date.now() / 1000
    readonly property var job: log.job
    readonly property bool on: vm.state === "active"
    readonly property bool known: job.titel !== undefined
    readonly property bool test: job.art === "test"
    // Nach 100 Minuten ohne Ende ist ein Lauf verloren gegangen (wie im Widget)
    readonly property bool working: on && known && !job.ende && now - job.start < 6000
    readonly property bool picture: working && log.frame > 0
    readonly property var steps: [qsTr("Vorbereiten"), qsTr("Programme kompilieren"), qsTr("Apps und Paket bauen"), qsTr("Systemabbild bauen"), qsTr("Probestart in der VM")]
    readonly property string headline: {
        if (vm.state === "") return qsTr("Nocta-Bau")
        if (vm.state === "activating") return qsTr("Die VM fährt hoch")
        if (vm.state === "deactivating") return qsTr("Die VM fährt herunter")
        if (!on) return qsTr("Gehege geschlossen, die VM ist aus")
        if (working) return test ? qsTr("Testet gerade") : qsTr("Baut gerade")
        if (!known) return qsTr("Wartet auf Arbeit")
        if (job.ende === "success") return test ? qsTr("Test bestanden, wartet auf Arbeit") : qsTr("Fertig, wartet auf Arbeit")
        if (job.ende === "cancelled") return qsTr("Abgebrochen, wartet auf Arbeit")
        return job.ende ? qsTr("Gescheitert, GitHub übernimmt") : qsTr("Wartet auf Arbeit")
    }
    readonly property color tone: working || (on && job.ende === "success") ? Theme.colorAccent
        : on && job.ende === "failure" ? Theme.colorWarning : Theme.colorTextTertiary

    function clock(s) {
        s = Math.max(0, Math.floor(s))
        return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0")
    }

    Component.onCompleted: { vm.ask(); log.poll() }
    // Verdeckt oder minimiert muss nichts mitlaufen; gelesen wird danach in einem Zug
    Timer { interval: 500; repeat: true; running: win.visibility !== Window.Minimized; onTriggered: { win.now = Date.now() / 1000; log.poll() } }
    Timer { interval: 3000; repeat: true; running: win.visibility !== Window.Minimized; onTriggered: vm.ask() }
    Shortcut { sequences: ["Escape", "Ctrl+Q", "Ctrl+W"]; onActivated: Qt.quit() }

    component Label: Text {
        color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
        elide: Text.ElideRight
    }

    ColumnLayout {
        anchors.fill: parent; anchors.margins: Theme.spacingXl
        spacing: Theme.spacingLg

        RowLayout {
            Layout.fillWidth: true; spacing: Theme.spacingLg
            Rectangle {
                id: dot
                Layout.preferredWidth: 10; Layout.preferredHeight: 10; radius: 5; color: win.tone
                SequentialAnimation on opacity {
                    running: win.working && Theme.durationSlow > 0; loops: Animation.Infinite
                    NumberAnimation { to: 0.35; duration: 900 }
                    NumberAnimation { to: 1; duration: 900 }
                    onStopped: dot.opacity = 1
                }
            }
            ColumnLayout {
                Layout.fillWidth: true; spacing: 2
                Label { Layout.fillWidth: true; text: win.headline; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
                Label { Layout.fillWidth: true; visible: win.on && win.known; text: win.known ? win.job.titel : ""; textFormat: Text.PlainText; color: Theme.colorTextSecondary }
            }
            Label { visible: win.working; text: win.working ? win.clock(win.now - win.job.start) : ""; font.pixelSize: Theme.fontSizeTitle; color: Theme.colorTextSecondary }
            Rectangle {
                Layout.preferredWidth: gh.implicitWidth + 28; Layout.preferredHeight: 30; radius: 15
                color: Qt.rgba(1, 1, 1, ghArea.containsMouse ? 0.14 : 0.08)
                Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                Label { id: gh; anchors.centerIn: parent; text: qsTr("Bei GitHub ansehen"); font.weight: Font.DemiBold }
                MouseArea { id: ghArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: vm.openRun(win.job.lauf || 0) }
            }
        }

        // Schritte, nur bei Updates
        RowLayout {
            visible: win.working && !win.test
            Layout.fillWidth: true; spacing: 6
            Repeater {
                model: win.steps
                delegate: ColumnLayout {
                    id: step
                    required property int index
                    required property string modelData
                    readonly property int at: win.working ? win.job.schritt - 1 : -1
                    Layout.fillWidth: true; Layout.preferredWidth: 1; spacing: 6
                    Rectangle {
                        Layout.fillWidth: true; Layout.preferredHeight: 6; radius: 3
                        color: step.index < step.at ? Theme.colorAccent : step.index === step.at ? Qt.alpha(Theme.colorAccent, 0.55) : Qt.rgba(1, 1, 1, 0.14)
                        Behavior on color { ColorAnimation { duration: Theme.durationSlow } }
                    }
                    Label { Layout.fillWidth: true; text: step.modelData; font.pixelSize: Theme.fontSizeCaption; color: step.index === step.at ? Theme.colorTextPrimary : Theme.colorTextTertiary }
                }
            }
        }

        GridLayout {
            Layout.fillWidth: true; Layout.fillHeight: true
            readonly property bool wide: width > 820
            columns: wide ? 2 : 1
            columnSpacing: Theme.spacingLg; rowSpacing: Theme.spacingLg

            // Das Test-Nocta
            Rectangle {
                visible: win.picture
                Layout.fillWidth: true; Layout.fillHeight: true; Layout.preferredWidth: 3; Layout.preferredHeight: 3
                radius: Theme.radiusLg; color: Qt.rgba(0, 0, 0, 0.35); border.width: 1; border.color: Theme.colorEdgeLightSoft
                Image {
                    anchors.fill: parent; anchors.margins: 10; anchors.bottomMargin: 34
                    fillMode: Image.PreserveAspectFit; cache: false; smooth: true; mipmap: true
                    source: win.picture ? "image://vm/" + log.frame : ""
                }
                Label {
                    anchors.horizontalCenter: parent.horizontalCenter; anchors.bottom: parent.bottom; anchors.bottomMargin: 10
                    text: qsTr("Test-Nocta, live. Bitte nicht füttern."); font.pixelSize: Theme.fontSizeCaption; color: Theme.colorTextTertiary
                }
            }

            // Laufende Ausgabe
            Rectangle {
                Layout.fillWidth: true; Layout.fillHeight: true; Layout.preferredWidth: 2; Layout.preferredHeight: 2
                radius: Theme.radiusLg; color: Qt.rgba(0, 0, 0, 0.35); border.width: 1; border.color: Theme.colorEdgeLightSoft
                clip: true
                ListView {
                    id: list
                    property bool stick: true
                    anchors.fill: parent; anchors.margins: 14
                    model: log; clip: true; boundsBehavior: Flickable.StopAtBounds
                    onMovementEnded: stick = atYEnd
                    onCountChanged: if (stick) Qt.callLater(positionViewAtEnd)
                    onHeightChanged: if (stick) Qt.callLater(positionViewAtEnd)
                    delegate: Text {
                        required property string line
                        width: ListView.view.width
                        text: line; textFormat: Text.PlainText; elide: Text.ElideRight
                        color: /\b(error|fehler|failed)\b/i.test(line) ? Theme.colorWarning : Theme.colorTextSecondary
                        font.family: Theme.fontFamilyMono; font.pixelSize: Theme.fontSizeCaption; lineHeight: 1.25
                    }
                    WheelHandler { // Mausrad nach oben hält an, ganz unten läuft es wieder mit
                        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                        onWheel: e => {
                            const d = e.pixelDelta.y || e.angleDelta.y / 2
                            const end = Math.max(list.originY, list.originY + list.contentHeight - list.height)
                            list.contentY = Math.max(list.originY, Math.min(end, list.contentY - d))
                            list.stick = list.contentY >= end - 2
                        }
                    }
                }
                Label {
                    visible: list.count === 0; anchors.centerIn: parent; color: Theme.colorTextTertiary
                    text: win.working ? qsTr("Gleich kommt was …") : qsTr("Gerade nichts zu sehen. Beim nächsten Auftrag läuft hier die Ausgabe mit.")
                    width: Math.min(implicitWidth, parent.width - 40); wrapMode: Text.Wrap; horizontalAlignment: Text.AlignHCenter
                }
            }
        }
    }
}
